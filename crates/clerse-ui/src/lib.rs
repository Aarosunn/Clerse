//! Clerse UI library: the pure model (`state`), pure scene data (`scene`, `fixtures`, `route`,
//! `select`; no gpui), the daemon socket client (`client`) and the gpui `views`.

pub mod attach;
pub mod client;
pub mod derive;
pub mod fixtures;
pub mod layout;
pub mod markdown;
pub mod menu;
pub mod menu_fixtures;
pub mod menu_live;
pub mod picker;
pub mod placement;
pub mod prefs;
pub mod reader;
pub mod reader_fixtures;
pub mod rename;
pub mod route;
pub mod scene;
pub mod select;
pub mod state;
pub mod ui_state;
pub mod undo;
pub mod viewer;
pub mod views;
