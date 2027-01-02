use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::servers::Servers;

mod checkouts;
mod claude;
mod commands;
mod counts;
mod diffs;
mod forge;
mod git;
mod harness;
mod kit;
mod launch;
mod panes;
mod partial;
mod socket;

pub use checkouts::*;
pub use claude::*;
pub use commands::*;
pub use counts::*;
pub use diffs::*;
pub use forge::*;
pub use git::*;
pub use harness::*;
pub use kit::*;
pub use launch::*;
pub use panes::*;
pub use partial::*;
pub use socket::*;

mod input;
pub use input::{Dialog, ResumeKeys, holds_paste, input_empty, shows_dialog};

#[cfg(test)]
mod tests;
