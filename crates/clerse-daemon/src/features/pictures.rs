//! Pictures on cards, for a window that fetches them by themselves (REMOTE.md §6).

use crate::App;
use crate::data::store::PictureOf;
use crate::errors::{bad_request, internal, not_found};
use crate::features::attachments::base64_len;
use base64::Engine;
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use clerse_protocol::{AttachmentId, Piece, RpcError, View, ViewId, ViewItem};

const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

pub(crate) fn left_out(mut view: View) -> View {
    if let Some(data) = view.item.data.take() {
        let bytes = base64_len(&data).and_then(|bytes| u32::try_from(bytes).ok());
        view.item.data_bytes = Some(bytes.unwrap_or_default());
    }
    view
}

pub(crate) fn keep(new: &mut ViewItem, stored: Option<&ViewItem>) -> Result<(), RpcError> {
    if new.data_bytes.take().is_some() && new.data.is_none() {
        new.data = stored.and_then(|item| item.data.clone());
        if new.data.is_none() {
            return Err(bad_request("data_bytes: there is no picture to keep"));
        }
    }
    Ok(())
}

pub(crate) fn read(
    app: &App,
    view: Option<ViewId>,
    attachment: Option<AttachmentId>,
    from: u64,
    most: u32,
) -> Result<Piece, RpcError> {
    let of = match (view, attachment) {
        (Some(view), None) => PictureOf::View(view),
        (None, Some(attachment)) => PictureOf::Attachment(attachment),
        _ => return Err(bad_request("give view_id or attachment_id, one of them")),
    };
    let first = from.min(1 << 32) / 3;
    let groups = (from % 3 + u64::from(most)).div_ceil(3);
    let part = app.store.picture_part(of, first * 4, groups * 4);
    let part = (part.map_err(internal)?).ok_or_else(|| not_found("no such picture"))?;
    let bytes = (part.in_all / 4 * 3).saturating_sub(part.padding);
    if from > bytes {
        return Err(bad_request(format!("from: the picture has {bytes} bytes")));
    }
    let decoded = LENIENT.decode(part.text).map_err(internal)?;
    let decoded = decoded.iter().skip((from % 3) as usize).take(most as usize);
    Ok(Piece {
        bytes,
        from,
        data: STANDARD.encode(decoded.copied().collect::<Vec<_>>()),
    })
}
