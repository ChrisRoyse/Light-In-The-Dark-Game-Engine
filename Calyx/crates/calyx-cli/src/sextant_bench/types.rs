use serde::Serialize;

#[derive(Serialize)]
pub(super) struct FileReadback {
    pub(super) path: String,
    pub(super) size: u64,
}
