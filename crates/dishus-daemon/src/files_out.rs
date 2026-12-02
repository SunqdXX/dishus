//! PC → phone file send (`dishus send`, beta). Protocol: `dishus_proto::files`.
//!
//! Each session that speaks session/3 gets an outbox. `dishus send` puts one file at a time in
//! it through the control socket and gets progress back; closing that connection (Ctrl-C)
//! cancels. The phone asks its user before taking anything, saves into its Downloads/DiShus
//! folder without overwriting, and says what it saved the file as.

use std::{path::Path, path::PathBuf, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use iroh::endpoint::{Connection, WriteError};
use tokio::{
    io::AsyncReadExt,
    sync::{mpsc, oneshot, watch},
    time::timeout,
};

use dishus_proto::{
    files::{
        CANCELLED, FileAnswer, FileOffer, FileRefusal, FileResult, MAX_FILE_FRAME, MAX_OFFER_NAME,
    },
    read_frame, write_frame,
};

/// How long the phone's user has to accept (the app itself gives up after 60 s).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(90);
/// After the last byte: time for the phone to put the file in place.
const RESULT_TIMEOUT: Duration = Duration::from_secs(60);
const CHUNK: usize = 64 * 1024;
pub const OUTBOX: usize = 4;

/// One file for the phone.
pub struct Outgoing {
    pub path: PathBuf,
    /// Bytes sent so far.
    pub progress: watch::Sender<u64>,
    /// The name the phone saved it as. Dropping the receiver cancels the transfer.
    pub done: oneshot::Sender<Result<String>>,
}

pub type Outbox = mpsc::Sender<Outgoing>;

/// Sends the session's files, one at a time, until the session ends (then the task is aborted
/// and any transfer in progress is dropped with it).
pub async fn serve(conn: Connection, mut rx: mpsc::Receiver<Outgoing>, who: String) {
    while let Some(mut job) = rx.recv().await {
        let shown = job.path.display().to_string();
        tracing::info!("files: sending {shown} to {who}");
        let r = send_one(&conn, &job.path, &job.progress, &mut job.done).await;
        match &r {
            Ok(saved) => tracing::info!("files: {who} saved {shown} as {saved}"),
            Err(e) => tracing::info!("files: {shown} not sent to {who}: {e:#}"),
        }
        let _ = job.done.send(r);
    }
}

/// The name offered to the phone: the file's own name, at most [`MAX_OFFER_NAME`] bytes. The
/// phone cleans it up further.
pub fn offer_name(path: &Path) -> String {
    let mut n = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "file".into());
    while n.len() > MAX_OFFER_NAME {
        n.pop();
    }
    n
}

/// What the phone's refusal means, for the person at the PC.
pub fn refusal_text(r: FileRefusal) -> String {
    match r {
        FileRefusal::Declined => "declined on the phone".into(),
        FileRefusal::NoSpace => "not enough free space on the phone".into(),
        FileRefusal::TooBig { max_bytes } => {
            format!(
                "too big: the phone takes files up to {} MB",
                max_bytes >> 20
            )
        }
        FileRefusal::Busy => "the phone is still receiving another file".into(),
        FileRefusal::Failed => "the phone could not save the file".into(),
        FileRefusal::Disabled => "the phone does not take files".into(),
    }
}

const CANCELLED_HERE: &str = "cancelled";

fn write_error(e: WriteError) -> anyhow::Error {
    match e {
        WriteError::Stopped(code) if code.into_inner() == u64::from(CANCELLED) => {
            anyhow!("cancelled on the phone")
        }
        e => anyhow!("connection lost: {e}"),
    }
}

async fn send_one(
    conn: &Connection,
    path: &Path,
    progress: &watch::Sender<u64>,
    done: &mut oneshot::Sender<Result<String>>,
) -> Result<String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    let size = file.metadata().await?.len();
    let (mut send, mut recv) = conn.open_bi().await.context("the phone is gone")?;
    // typing and pings go first; a file only uses what is left
    let _ = send.set_priority(-1);
    let offer = FileOffer {
        name: offer_name(path),
        size,
    };
    write_frame(&mut send, &offer, MAX_FILE_FRAME).await?;

    let answer: FileAnswer = tokio::select! {
        a = timeout(ANSWER_TIMEOUT, read_frame(&mut recv, MAX_FILE_FRAME)) => {
            a.map_err(|_| anyhow!("the phone did not answer within {} s", ANSWER_TIMEOUT.as_secs()))?
                .context("the phone did not answer")?
        }
        _ = done.closed() => {
            let _ = send.reset(CANCELLED.into());
            bail!(CANCELLED_HERE);
        }
    };
    if let FileAnswer::Refuse(r) = answer {
        bail!(refusal_text(r));
    }

    let mut buf = vec![0u8; CHUNK];
    let mut sent = 0u64;
    while sent < size {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            let _ = send.reset(CANCELLED.into());
            bail!("the file got shorter while it was being sent");
        }
        // A file that grows while it's sent: only the announced size goes.
        let n = n.min(usize::try_from(size - sent).unwrap_or(usize::MAX));
        tokio::select! {
            r = send.write_all(&buf[..n]) => r.map_err(write_error)?,
            _ = done.closed() => {
                let _ = send.reset(CANCELLED.into());
                bail!(CANCELLED_HERE);
            }
        }
        sent += n as u64;
        progress.send_replace(sent);
    }
    send.finish()?;

    // Everything is sent: from here on the phone keeps the file, so there is nothing to cancel.
    let result: FileResult = timeout(RESULT_TIMEOUT, read_frame(&mut recv, MAX_FILE_FRAME))
        .await
        .map_err(|_| anyhow!("the phone did not confirm the file"))?
        .context("connection lost before the phone confirmed the file")?;
    match result {
        FileResult::Saved { name } => Ok(name),
        FileResult::Failed => bail!("the phone could not save the file"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_names() {
        assert_eq!(offer_name(Path::new("/home/u/a b.txt")), "a b.txt");
        assert_eq!(offer_name(Path::new("/")), "file");
        let long = format!("/tmp/{}é.bin", "x".repeat(MAX_OFFER_NAME));
        let n = offer_name(Path::new(&long));
        assert!(n.len() <= MAX_OFFER_NAME && n.starts_with("xxx"));
    }

    #[test]
    fn refusals_name_the_phone() {
        assert_eq!(refusal_text(FileRefusal::Declined), "declined on the phone");
        assert_eq!(
            refusal_text(FileRefusal::TooBig {
                max_bytes: 4096 << 20
            }),
            "too big: the phone takes files up to 4096 MB"
        );
    }
}
