//! End-to-end: real socket, real SQLite, `clerse-fake-claude` replaying recorded fixtures.
//! One test target, so the harness compiles once; a new test goes in the file of its topic.

mod accounts;
mod attachments;
mod btw;
mod chats;
mod clear;
mod harness;
mod permissions;
mod plan;
mod resend;
mod sessions;
mod startup;
mod turns;
mod usage;
mod views;
