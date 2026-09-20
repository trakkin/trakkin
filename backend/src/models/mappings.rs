#[derive(Clone, Debug, Eq, PartialEq, sqlx::FromRow)]
pub struct MappingSource {
    pub id: String,
    pub display_name: String,
    pub repository: String,
    pub branch: String,
    pub revision: Option<String>,
    pub mapping_count: i64,
    pub checked_at: Option<time::OffsetDateTime>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddMappingSource {
    pub display_name: String,
    pub repository: String,
    pub branch: String,
}
