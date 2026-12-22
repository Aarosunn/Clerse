//! What a chat cannot do because of its CLI (`Account::capabilities`), and the words for it: said where
//! the user would start it, not by an error after the click.

use super::agent_name;
use clerse_protocol::{Account, AccountId, Driver};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    /// btw, and the description a CLI writes: both are `Capabilities::asides`.
    Asides,
    Images,
}

/// Why a chat on `account` has no `what`. `None`: it has, or the account is not known (yet).
pub fn lacks(accounts: &[Account], account: AccountId, what: Lack) -> Option<String> {
    let a = accounts.iter().find(|a| a.id == account)?;
    let (has, says) = match what {
        Lack::Asides => (a.capabilities.asides, "does not answer side questions here"),
        Lack::Images => (a.capabilities.images, "takes no images here"),
    };
    (!has).then(|| format!("{} {says}", agent_name(a.driver)))
}

/// The note of a row that `driver` does not have.
pub fn not_with(driver: Driver) -> &'static str {
    match driver {
        Driver::Claude => "not with Claude",
        Driver::Codex => "not with Codex",
        Driver::Antigravity => "not with Antigravity",
        Driver::Unknown => "not with this account",
    }
}
