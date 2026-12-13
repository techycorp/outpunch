//! The claims about outside systems the client relies on (docs/testing.md). Cargo discovers only
//! `tests/*.rs`, so each file under `tests/claims/` is pulled in here.

#[path = "claims/claim_heroku.rs"]
mod claim_heroku;
#[path = "claims/claim_rustls.rs"]
mod claim_rustls;
