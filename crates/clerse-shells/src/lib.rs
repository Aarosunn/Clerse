//! One shell in a pseudo terminal of its own (docs/spec/TERMINAL.md, "The shell").
#![cfg(target_os = "linux")]

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;

pub struct Start {
    pub program: PathBuf,
    pub folder: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    pub size: Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Shown {
    Bytes(Vec<u8>),
    End(Exit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal(i32),
}

pub struct Shell;

pub struct Output;

pub fn open(_start: &Start) -> io::Result<(Shell, Output)> {
    Ok((Shell, Output))
}

impl Shell {
    pub async fn write(&self, _bytes: &[u8]) -> io::Result<()> {
        Ok(())
    }

    pub fn resize(&self, _size: Size) -> io::Result<()> {
        Ok(())
    }

    pub fn is_busy(&self) -> io::Result<bool> {
        Ok(false)
    }

    pub async fn close(&self) -> io::Result<()> {
        Ok(())
    }
}

impl Output {
    pub async fn next(&mut self) -> io::Result<Option<Shown>> {
        Ok(None)
    }
}
