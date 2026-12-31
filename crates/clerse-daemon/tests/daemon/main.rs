//! End-to-end: real socket, real SQLite, `clerse-fake-claude` replaying recorded fixtures.
//! `codex_chats` does the same with `clerse-fake-codex`.
//! One test target, so the harness compiles once; a new test goes in the file of its topic.

mod accounts;
mod agent_tools;
mod agents;
mod agy_chats;
mod attachments;
mod broken;
mod btw;
mod canvases;
mod chat_nodes;
mod chats;
mod clear;
mod codex_chats;
mod collections;
mod describe;
mod doors;
mod edits;
mod figures;
mod folder;
mod fresh;
mod harness;
mod links;
mod messages;
mod models;
mod new_chats;
mod outputs;
mod own_turns;
mod permissions;
mod plan;
mod projects;
mod repos;
mod resend;
mod rough;
mod same_folder;
mod saved_prompts;
mod send_message;
mod send_saved;
mod sessions;
mod shells;
mod spawned;
mod startup;
mod turns;
mod usage;
mod views;
mod wipe;
