//! Local control socket protocol between `dishus` (CLI) and the daemon. Same framing as the
//! network protocol. The socket is 0600 in `$XDG_RUNTIME_DIR/dishus/` and the daemon also checks
//! the peer's uid.

use serde::{Deserialize, Serialize};

use crate::frame::Validate;

pub const MAX_IPC_FRAME: usize = 256 * 1024;
/// Longest path `dishus send` passes to the daemon (bytes).
pub const MAX_SEND_PATH: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IpcRequest {
    Status,
    List,
    /// Open the pairing window and return the pairing link.
    Pair,
    ClosePairing,
    Revoke {
        selector: String,
    },
    Renew {
        selector: String,
        days: u16,
    },
    /// Cut every session and lock down until `Unlock`.
    Kill,
    Unlock,
    /// Run the screen-capture permission dialog now (user is at the PC).
    SetupCapture,
    /// Send this file (absolute path) to the connected phone (beta). The daemon answers with
    /// [`IpcResponse::Progress`] frames, then one `Ok` (the name the phone saved it as) or
    /// `Error`. Closing the connection cancels the transfer.
    SendFile {
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcDevice {
    pub id: String,
    pub name: String,
    pub paired_at: u64,
    pub expires_at: u64,
    pub last_seen: u64,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcSession {
    pub id: String,
    pub name: String,
    pub since: u64,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcStatus {
    pub version: String,
    pub pc_name: String,
    pub endpoint_id: String,
    pub relays: Vec<String>,
    pub direct_addrs: Vec<String>,
    pub lockdown: bool,
    pub pairing_open: bool,
    pub sessions: Vec<IpcSession>,
    pub devices: usize,
    pub capture_backend: String,
    pub input_backend: String,
    /// "off", or where files from the phone go and how many came since the daemon started.
    pub files: String,
    /// "off", or the port of the SSH server and how many terminals are open.
    pub ssh: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IpcResponse {
    Status(Box<IpcStatus>),
    Devices(Vec<IpcDevice>),
    Pairing {
        uri: String,
        ttl_secs: u64,
    },
    Ok(String),
    Error(String),
    /// A file going to the phone: bytes sent so far (0 while the phone's user decides).
    Progress {
        sent: u64,
        size: u64,
    },
}

impl Validate for IpcRequest {
    fn validate(&self) -> Result<(), &'static str> {
        match self {
            IpcRequest::Revoke { selector } | IpcRequest::Renew { selector, .. }
                if selector.is_empty() || selector.len() > 128 =>
            {
                Err("bad selector")
            }
            IpcRequest::SendFile { path } if path.is_empty() || path.len() > MAX_SEND_PATH => {
                Err("bad path")
            }
            _ => Ok(()),
        }
    }
}

impl Validate for IpcResponse {
    fn validate(&self) -> Result<(), &'static str> {
        Ok(())
    }
}
