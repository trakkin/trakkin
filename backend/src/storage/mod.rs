pub mod activity;
pub(crate) mod audit;
pub mod auth;
pub mod catalog;
pub mod connections;
pub mod database;
pub mod discovery;
pub mod images;
pub mod mappings;
pub mod sync;

/// Escapes text for `LIKE`, so that it only matches itself.
fn escape_like(text: &str) -> String {
    text.replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_")
}

/// A `LIKE` pattern for values that contain the text.
fn contains_pattern(text: &str) -> String {
    format!("%{}%", escape_like(text))
}
