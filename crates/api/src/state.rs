use sqlx::PgPool;

/// State shared by all route handlers.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
}
