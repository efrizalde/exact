#![forbid(unsafe_code)]

//! The account link (LLP 1172.009 E5, E11, E15; LLP 1172.026 §1.2): a plan that declares
//! `partition account keep-sealed` links this crate, and no other plan does (P9). It answers
//! the account sources from the committed login, fills a declared header's credential under
//! its grant in the moment the request is sent, and keeps exactly the signed-in account's
//! partition open, swapping engines at every change of login, whichever session made it.

mod account;
mod door;
mod fence;
mod headers;
mod product;
mod refresh;
mod shared;
mod sign_in;
mod work;

pub use account::{account_value, outcome_value, state_name};
pub use door::{
    AccountDoor, AccountEngine, Directories, DoorCapability, DoorConfig, Opener, Outbound, Phase,
};
pub use fence::{Engine, Fence, Fenced, FencedDirectory, FencedStore};
pub use headers::fill;
pub use product::Product;
pub use refresh::{RefreshTicket, RefreshWork, Refreshing};
pub use shared::{Committed, SharedStore, Unheld};
pub use sign_in::{Exchanged, SignInStep, SignInTicket, SignInWork};
pub use work::{DoorWork, Outgoing};
