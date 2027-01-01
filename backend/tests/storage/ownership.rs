use trakkin::{
    adapters::contract::{AdapterImageReference, AdapterKey},
    models::{
        auth::OWNER_ID,
        catalog::{Artwork, ArtworkShape, Item},
    },
    storage::{
        catalog::CatalogStore,
        images::{ImageAccessError, PostgresImageRepository},
    },
};
use uuid::Uuid;

use crate::support::{catalog, connections};

#[tokio::test]
async fn connections_and_remote_accounts_cannot_cross_user_boundaries() {
    let database = catalog::seeded_database().await;
    let pool = &database.pool;
    let other: Uuid =
        sqlx::query_scalar("INSERT INTO app_users (name) VALUES ('Reader') RETURNING id")
            .fetch_one(pool)
            .await
            .unwrap();
    let moved = sqlx::query("UPDATE connections SET user_id = $1 WHERE id = $2")
        .bind(other)
        .bind(catalog::connection_id(catalog::SOURCE))
        .execute(pool)
        .await
        .unwrap_err();
    let moved = moved.as_database_error().unwrap();
    assert_eq!(moved.code().as_deref(), Some("23514"));

    let connection = Uuid::new_v4();
    connections::seed(pool, other, connection, catalog::PROVIDER, "ready").await;
    let duplicate = sqlx::query(
        r#"
INSERT INTO accounts (
    id, connection_id, provider_key_namespace, provider_key_value,
    display_name, first_seen_at, last_seen_at
) VALUES (
    $1, $2, 'fixture', $3, 'Account', current_timestamp, current_timestamp
)
"#,
    )
    .bind(Uuid::new_v4())
    .bind(connection)
    .bind(catalog::account_id(catalog::SOURCE).to_string())
    .execute(pool)
    .await
    .unwrap_err();
    let duplicate = duplicate.as_database_error().unwrap();
    assert_eq!(duplicate.constraint(), Some("account_owner"));
}

#[tokio::test]
async fn images_belong_to_the_user_who_can_open_their_owner() {
    let database = catalog::seeded_database().await;
    let images = PostgresImageRepository::new(database.pool.clone());
    let connection = catalog::connection_id(catalog::SOURCE);
    let other = Uuid::from_u128(99);
    for missing in [
        images.connection_icon(OWNER_ID, connection).await,
        images.source_icon(OWNER_ID, catalog::SOURCE).await,
    ] {
        assert!(matches!(missing, Err(ImageAccessError::NotFound)));
    }
    assert!(matches!(
        images.provider_icon(catalog::PROVIDER).await,
        Err(ImageAccessError::NotFound)
    ));
    for statement in [
        r#"
UPDATE provider_installations
SET metadata = '{"icon": "data:image/png;base64,iVBORw0KGgo="}'
"#,
        "UPDATE connections SET icon = 'avatar'",
        "UPDATE sources SET icon = 'composite'",
    ] {
        sqlx::query(statement)
            .execute(&database.pool)
            .await
            .unwrap();
    }
    let icon = images.provider_icon(catalog::PROVIDER).await.unwrap();
    assert_eq!(icon.content_type, "image/png");
    assert_eq!(icon.content, b"\x89PNG\r\n\x1a\n");

    let store = CatalogStore::new(database.pool.clone());
    let source = store.target(catalog::SOURCE).await.unwrap();
    let album = Item {
        key: "album".into(),
        title: "Album".into(),
        artwork: Artwork {
            square: Some("cover".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    store.record(&source, &album).await.unwrap();
    let artwork = |user, shape| images.item_artwork(user, catalog::SOURCE, "album", shape);
    let key = AdapterKey::new("fixture", catalog::SOURCE.to_string());
    for (target, expected) in [
        (
            images.connection_icon(OWNER_ID, connection).await,
            AdapterImageReference::ConnectionIcon("avatar".into()),
        ),
        (
            images.source_icon(OWNER_ID, catalog::SOURCE).await,
            AdapterImageReference::LibraryIcon {
                library: key.clone(),
                key: "composite".into(),
            },
        ),
        (
            artwork(OWNER_ID, ArtworkShape::Square).await,
            AdapterImageReference::ItemArtwork {
                library: key,
                item: "album".into(),
                key: "cover".into(),
            },
        ),
    ] {
        let target = target.unwrap();
        assert_eq!(target.access.connection_id, connection);
        assert_eq!(target.image, expected);
    }
    for hidden in [
        artwork(OWNER_ID, ArtworkShape::Portrait).await,
        artwork(other, ArtworkShape::Square).await,
        images.connection_icon(other, connection).await,
        images.source_icon(other, catalog::SOURCE).await,
    ] {
        assert!(matches!(hidden, Err(ImageAccessError::NotFound)));
    }
}
