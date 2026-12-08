//! Where the socket and the data live. No hard-coded paths: env override, else `directories`.

use std::path::PathBuf;

/// Socket path: `$CLERSE_SOCKET`, else the per-user runtime dir, else the data dir.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_SOCKET") {
        return p.into();
    }
    let dirs = project_dirs();
    dirs.runtime_dir()
        .unwrap_or_else(|| dirs.data_local_dir())
        .join("clerse.sock")
}

/// Data dir (SQLite lives here): `$CLERSE_DATA_DIR`, else the OS data dir.
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_DATA_DIR") {
        return p.into();
    }
    project_dirs().data_dir().to_path_buf()
}

fn project_dirs() -> directories::ProjectDirs {
    directories::ProjectDirs::from("dev", "clerse", "clerse")
        .expect("no home directory; set CLERSE_DATA_DIR and CLERSE_SOCKET")
}
