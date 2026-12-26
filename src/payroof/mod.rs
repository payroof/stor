//! The Payroof payment server: its client and connection, the webhooks it sends (the only
//! source of payment events), and webhook signatures.
pub mod client;
pub mod connect;
pub mod signature;
pub mod webhook;
