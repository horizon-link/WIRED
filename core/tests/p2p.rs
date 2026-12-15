//! Several real nodes talking over localhost: joining, chatting, catching up
//! after being offline, and relaying through a friend.

use std::{path::Path, time::Duration};

use tempfile::TempDir;
use wired_core::{Network, Node, Options};

async fn open(dir: &Path) -> Node {
    Node::open(
        dir,
        Options {
            network: Network::LocalOnly,
            redial_every: Duration::from_millis(150),
        },
    )
    .await
    .unwrap()
}

async fn until(what: &str, check: impl Fn() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for: {what}");
}

fn general(node: &Node) -> String {
    node.channels()
        .iter()
        .find(|c| c.name == "general")
        .expect("general channel")
        .id
        .clone()
}

fn texts(node: &Node) -> Vec<String> {
    node.messages(&general(node), None, 100)
        .unwrap()
        .messages
        .into_iter()
        .map(|m| m.text)
        .collect()
}

/// A creates a group and B joins it. Returns both, connected.
async fn pair(a_dir: &TempDir, b_dir: &TempDir) -> (Node, Node) {
    let a = open(a_dir.path()).await;
    a.create_group("friends", "ana").unwrap();
    let invite = a.create_invite(24).await.unwrap();
    let b = open(b_dir.path()).await;
    assert_eq!(b.join(&invite, "kei").unwrap(), "friends");
    until("b finishes joining", || {
        b.status().group.is_some() && !b.channels().is_empty()
    })
    .await;
    until("a sees b", || {
        a.members().iter().any(|m| m.name == "kei" && m.online)
    })
    .await;
    (a, b)
}

#[tokio::test]
async fn join_and_chat_both_ways() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;

    assert_eq!(b.status().group.unwrap().name, "friends");
    assert!(!b.status().joining);
    let names: Vec<_> = b.members().into_iter().map(|m| m.name).collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"ana".to_string()));

    a.send(&general(&a), "hello from ana").unwrap();
    until("b gets it", || texts(&b) == ["hello from ana"]).await;
    b.send(&general(&b), "hi ana").unwrap();
    until("a gets the reply", || {
        texts(&a) == ["hello from ana", "hi ana"]
    })
    .await;

    let page = a.messages(&general(&a), None, 10).unwrap();
    assert!(page.messages[0].mine);
    assert_eq!(page.messages[1].author.name, "kei");
    assert!(!page.messages[1].late);
}

#[tokio::test]
async fn messages_wait_for_you_while_you_are_offline() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    b.mark_read(&general(&b)).unwrap();

    b.shutdown().await;
    until("a sees b go offline", || {
        a.members().iter().any(|m| m.name == "kei" && !m.online)
    })
    .await;
    a.send(&general(&a), "sent while you were away").unwrap();
    let sent_at = a.messages(&general(&a), None, 1).unwrap().messages[0].ts;

    // B comes back (same folder, so same identity and history) and catches up.
    let b = open(db.path()).await;
    until("b catches up", || texts(&b) == ["sent while you were away"]).await;

    let page = b.messages(&general(&b), None, 10).unwrap();
    assert_eq!(
        page.messages[0].ts, sent_at,
        "keeps the time it was written"
    );
    assert_eq!(
        page.first_unread.as_deref(),
        Some(page.messages[0].id.as_str())
    );
    assert_eq!(b.unread_counts().unwrap().get(&general(&b)), Some(&1));

    b.mark_read(&general(&b)).unwrap();
    assert!(b.unread_counts().unwrap().is_empty());
    assert_eq!(
        b.messages(&general(&b), None, 10).unwrap().first_unread,
        None
    );
}

#[tokio::test]
async fn a_friend_passes_messages_along() {
    let (da, db, dc) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (a, b) = pair(&da, &db).await;

    // C is invited by B and only ever learns B's address from the invite.
    let invite = b.create_invite(24).await.unwrap();
    let c = open(dc.path()).await;
    c.join(&invite, "mika").unwrap();
    until("c joins", || {
        c.status().group.is_some() && c.members().len() == 3
    })
    .await;
    until("a knows c", || a.members().len() == 3).await;

    c.shutdown().await;
    a.send(&general(&a), "for mika").unwrap();
    until("b has it", || texts(&b) == ["for mika"]).await;
    a.shutdown().await; // the author is gone too

    let c = open(dc.path()).await;
    until("c gets ana's message from kei", || {
        texts(&c) == ["for mika"]
    })
    .await;
    let page = c.messages(&general(&c), None, 10).unwrap();
    assert_eq!(page.messages[0].author.name, "ana");
}

#[tokio::test]
async fn invites_work_once() {
    let (da, db, dc) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let a = open(da.path()).await;
    a.create_group("friends", "ana").unwrap();
    let invite = a.create_invite(24).await.unwrap();

    let b = open(db.path()).await;
    b.join(&invite, "kei").unwrap();
    until("b joins", || b.status().group.is_some()).await;

    let c = open(dc.path()).await;
    c.join(&invite, "mallory").unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        c.status().group.is_none(),
        "a used invite must not work again"
    );
    assert!(c.status().joining);
    assert_eq!(a.members().len(), 2);
    assert!(!a.connected().contains(&c.id().to_string()));
}

#[tokio::test]
async fn forged_invites_get_nowhere() {
    let (da, dm) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let a = open(da.path()).await;
    a.create_group("friends", "ana").unwrap();
    a.send(&general(&a), "private").unwrap();
    let real = a.create_invite(24).await.unwrap();

    // Same group and address, but a made-up token.
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut ticket: serde_json::Value = serde_json::from_slice(
        &URL_SAFE_NO_PAD
            .decode(real.trim_start_matches("wired1"))
            .unwrap(),
    )
    .unwrap();
    ticket["token"] = "made-up-token".into();
    let forged = format!(
        "wired1{}",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&ticket).unwrap())
    );

    let m = open(dm.path()).await;
    m.join(&forged, "mallory").unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(m.status().group.is_none());
    assert!(m.channels().is_empty(), "nothing from the group leaked");
    assert_eq!(a.members().len(), 1);
}

#[tokio::test]
async fn names_and_channels_sync() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    b.set_name("kei2").unwrap();
    until("a sees the new name", || {
        a.members().iter().any(|m| m.name == "kei2")
    })
    .await;
    a.create_channel("Music").unwrap();
    until("b sees the channel", || {
        b.channels().iter().any(|c| c.name == "music")
    })
    .await;
    assert!(a.create_channel("music").is_err(), "no duplicate names");
}

#[tokio::test]
async fn bad_input_is_refused_with_a_reason() {
    let d = TempDir::new().unwrap();
    let a = open(d.path()).await;
    assert!(a.join("not an invite", "ana").is_err());
    assert!(a.create_group("", "ana").is_err());
    a.create_group("friends", "ana").unwrap();
    assert!(a.create_group("again", "ana").is_err());
    assert!(a.send(&general(&a), "   ").is_err());
    assert!(a.send(&general(&a), &"x".repeat(4001)).is_err());
    assert!(a.send("nope", "hi").is_err());
    let own = a.create_invite(1).await.unwrap();
    let d2 = TempDir::new().unwrap();
    let same_key_folder = d2.path();
    // restoring a's key elsewhere makes that node a, so its own invite is refused
    wired_core::restore_identity(same_key_folder, &a.export_identity()).unwrap();
    let twin = open(same_key_folder).await;
    assert_eq!(twin.id(), a.id());
    assert!(twin.join(&own, "ana").is_err());
}
