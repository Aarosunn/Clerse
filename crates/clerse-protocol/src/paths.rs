use std::path::{Path, PathBuf};

pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_SOCKET") {
        return p.into();
    }
    let dirs = project_dirs();
    dirs.runtime_dir()
        .unwrap_or_else(|| dirs.data_local_dir())
        .join("clerse.sock")
}

pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_DATA_DIR") {
        return p.into();
    }
    project_dirs().data_dir().to_path_buf()
}

/// Not v0.1.0's `clerse.db` (ADR 0027).
pub const DB_FILE: &str = "canvas.db";

pub fn clerse_home() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_HOME").filter(|p| !p.is_empty()) {
        return p.into();
    }
    if std::env::var_os("CLERSE_DATA_DIR").is_some() {
        return data_dir().join("projects");
    }
    directories::BaseDirs::new()
        .expect("no home directory; set CLERSE_HOME")
        .home_dir()
        .join(".clerse")
}

fn project_dirs() -> directories::ProjectDirs {
    directories::ProjectDirs::from("dev", "clerse", "clerse")
        .expect("no home directory; set CLERSE_DATA_DIR and CLERSE_SOCKET")
}

pub fn folder_names(folders: &[&str]) -> Vec<String> {
    let paths: Vec<Vec<_>> = (folders.iter())
        .map(|path| Path::new(path).components().collect())
        .collect();
    let end = |i: usize, parts: usize| {
        let path = &paths[i];
        &path[path.len().saturating_sub(parts)..]
    };
    let name = |i: usize| {
        let taken = |parts| (0..paths.len()).any(|j| j != i && end(j, parts) == end(i, parts));
        let whole = paths[i].len();
        let parts = (1..whole).find(|&parts| !taken(parts)).unwrap_or(whole);
        let name: PathBuf = end(i, parts).iter().collect();
        name.display().to_string()
    };
    (0..paths.len()).map(name).collect()
}
