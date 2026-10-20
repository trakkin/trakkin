use serde::Serialize;
use uuid::Uuid;

pub const OWNER_ID: Uuid = Uuid::from_u128(1);

#[derive(Clone, Serialize, sqlx::FromRow)]
pub struct User {
    pub id: Uuid,
    pub name: String,
}

impl User {
    pub(crate) fn shared() -> Self {
        Self {
            id: OWNER_ID,
            name: "Everyone".into(),
        }
    }
}
