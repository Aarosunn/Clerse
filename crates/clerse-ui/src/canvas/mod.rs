//! The canvas: camera and fit, the world layer, layout and placement of windows, the scene
//! data, selection, chat sections and their Views windows, and the workbench's canvas-side impls
//! (window moves, drag and resize, glide, chat switcher, save).

pub mod branches;
pub mod camera;
pub mod carry;
pub mod carrying;
pub mod drag;
pub mod expand;
pub mod fit;
pub mod landing;
pub mod layout;
pub mod motion;
pub mod paint;
pub mod placement;
pub mod relax;
pub mod resize;
pub mod scene;
pub mod section;
pub mod select;
pub mod split_tree;
pub mod views_window;

mod chats;
mod glide;
mod save;
mod sizes;
mod window_moves;
