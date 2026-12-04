//! The PC's update check against a local fake of GitHub's release list: what is sent, what is
//! offered, once a day, once per version, and failures.

use std::sync::{Arc, Mutex};

use dishus_daemon::backend::{NoCapture, NullInput, TrackedInput};
use dishus_daemon::config::{Config, UpdatesConfig};
use dishus_daemon::devices::DeviceStore;
use dishus_daemon::notify::Notifier;
use dishus_daemon::paths::Paths;
use dishus_daemon::state::AppState;
use dishus_daemon::updates::{self, Seen};
use dishus_proto::update::Platform;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Serves `answers` in turn (status, body) over plain HTTP; records each request's head.
async fn fake_github(answers: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/repos/SunqdXX/dishus/releases",
        l.local_addr().unwrap()
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        for (status, body) in answers {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let mut n = 0;
            while !buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                n += s.read(&mut buf[n..]).await.unwrap();
            }
            log.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf[..n]).into_owned());
            let head = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(head.as_bytes()).await.unwrap();
            s.write_all(body.as_bytes()).await.unwrap();
            s.shutdown().await.ok();
        }
    });
    (url, seen)
}

fn release(tag: &str, pre: bool) -> String {
    let v = tag.trim_start_matches('v');
    let file = Platform::this_pc().file_name(v);
    format!(
        r#"{{"tag_name":"{tag}","prerelease":{pre},"draft":false,"body":"notes","html_url":"https://github.com/SunqdXX/dishus/releases/tag/{tag}","assets":[{{"name":"{file}","size":5,"browser_download_url":"https://x/{file}"}},{{"name":"SHA256SUMS","size":5,"browser_download_url":"https://x/SHA256SUMS"}}]}}"#
    )
}

fn state(
    dir: &std::path::Path,
    updates: UpdatesConfig,
) -> (Arc<AppState>, tokio::sync::mpsc::Receiver<(String, String)>) {
    let paths = Paths::under(dir);
    paths.ensure().unwrap();
    let (notifier, rx) = Notifier::channel();
    let st = AppState::new(
        paths,
        Config {
            updates,
            ..Default::default()
        },
        DeviceStore::default(),
        TrackedInput::new(Box::new(NullInput)),
        Arc::new(NoCapture("test".into())),
        notifier,
    );
    (Arc::new(st), rx)
}

#[tokio::test]
async fn only_the_version_is_sent() {
    let (url, reqs) = fake_github(vec![(200, "[]".into())]).await;
    assert_eq!(updates::fetch_from(&url, false).await.unwrap(), None);
    let req = reqs.lock().unwrap()[0].to_lowercase();
    let lines: Vec<&str> = req.lines().filter(|l| !l.is_empty()).collect();
    assert!(
        lines[0].starts_with("get /repos/sunqdxx/dishus/releases http/1.1"),
        "{req}"
    );
    let mut headers: Vec<&str> = lines[1..]
        .iter()
        .map(|l| l.split(':').next().unwrap())
        .collect();
    headers.sort();
    // Exactly these headers: no cookie, no ID, no token.
    assert_eq!(headers, ["accept", "host", "user-agent"], "{req}");
    assert!(
        req.contains(&format!("user-agent: dishus/{}", dishus_proto::VERSION)),
        "{req}"
    );
}

#[tokio::test]
async fn offers_a_newer_stable_release_and_betas_only_when_asked() {
    let list = format!("[{},{}]", release("v99.69", true), release("v99.31", false));
    let (url, _) = fake_github(vec![(200, list.clone()), (200, list)]).await;
    let o = updates::fetch_from(&url, false).await.unwrap().unwrap();
    assert_eq!((o.version.as_str(), o.prerelease), ("99.31", false));
    let o = updates::fetch_from(&url, true).await.unwrap().unwrap();
    assert_eq!((o.version.as_str(), o.prerelease), ("99.69", true));
}

#[tokio::test]
async fn errors_are_reported_not_offered() {
    let huge = format!("[{}]", " ".repeat(dishus_proto::update::MAX_API_BYTES + 10));
    let (url, _) = fake_github(vec![
        (403, r#"{"message":"API rate limit exceeded"}"#.into()),
        (200, "<html>".into()),
        (200, huge),
    ])
    .await;
    let e = updates::fetch_from(&url, false).await.unwrap_err();
    assert!(format!("{e:#}").contains("403"), "{e:#}");
    assert!(updates::fetch_from(&url, false).await.is_err());
    let e = updates::fetch_from(&url, false).await.unwrap_err();
    assert!(format!("{e:#}").contains("too large"), "{e:#}");
    let e = updates::fetch_from("http://127.0.0.1:9/nothing", false)
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("could not reach GitHub"), "{e:#}");
}

#[tokio::test]
async fn notifies_once_per_version_and_asks_at_most_once_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let (st, mut rx) = state(dir.path(), UpdatesConfig::default());
    let one = format!("[{}]", release("v99.31", false));
    let two = format!(
        "[{},{}]",
        release("v99.69", false),
        release("v99.31", false)
    );
    let (url, reqs) = fake_github(vec![(200, one.clone()), (200, one), (200, two)]).await;
    let file = dir.path().join("state/dishus/update-check");
    let seen = || Seen::parse(&std::fs::read_to_string(&file).unwrap());

    // First round: asks, notifies.
    assert_eq!(
        updates::round_from(&st, &url).await.unwrap().version,
        "99.31"
    );
    let (title, body) = rx.try_recv().unwrap();
    assert_eq!(title, "DiShus 99.31 is available");
    assert!(
        body.contains(&format!("You have {}", dishus_proto::VERSION)),
        "{body}"
    );
    assert!(
        body.contains("https://github.com/SunqdXX/dishus/releases/tag/v99.31"),
        "{body}"
    );
    assert_eq!(seen().notified, "99.31");

    // Same day: no request at all.
    assert!(updates::round_from(&st, &url).await.is_none());
    assert_eq!(reqs.lock().unwrap().len(), 1);

    // A day later, same version: asks, but no second notification.
    let mut s = seen();
    s.checked -= dishus_proto::update::CHECK_EVERY_SECS;
    std::fs::write(&file, s.render()).unwrap();
    assert_eq!(
        updates::round_from(&st, &url).await.unwrap().version,
        "99.31"
    );
    assert!(rx.try_recv().is_err(), "notified twice for one version");

    // Another day, a newer version: notifies again.
    let mut s = seen();
    s.checked -= dishus_proto::update::CHECK_EVERY_SECS;
    std::fs::write(&file, s.render()).unwrap();
    assert_eq!(
        updates::round_from(&st, &url).await.unwrap().version,
        "99.69"
    );
    assert_eq!(rx.try_recv().unwrap().0, "DiShus 99.69 is available");
    assert_eq!(reqs.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_failed_check_still_waits_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let (st, mut rx) = state(dir.path(), UpdatesConfig::default());
    let (url, reqs) = fake_github(vec![(500, "oops".into())]).await;
    assert!(updates::round_from(&st, &url).await.is_none());
    assert!(updates::round_from(&st, &url).await.is_none());
    assert_eq!(reqs.lock().unwrap().len(), 1);
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn turned_off_means_no_request() {
    let dir = tempfile::tempdir().unwrap();
    let (st, _rx) = state(
        dir.path(),
        UpdatesConfig {
            check: false,
            beta: false,
        },
    );
    // spawn() returns without starting anything; doctor says so.
    updates::spawn(st);
    assert!(updates::doctor_report(false, false).contains("check = false"));
    assert!(!dir.path().join("state/dishus/update-check").exists());
}
