use clerse_math::edit::Editor;

pub(crate) fn typed(keys: &str) -> Editor {
    let mut editor = Editor::typed("");
    editor.type_text(keys);
    editor
}
