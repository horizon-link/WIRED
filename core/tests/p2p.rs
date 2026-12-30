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

fn chat(node: &Node) -> String {
    node.channels()
        .iter()
        .find(|c| c.name == "chat")
        .expect("chat channel")
        .id
        .clone()
}

fn texts(node: &Node) -> Vec<String> {
    node.messages(&chat(node), None, 100)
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
        b.status().group.is_some() && !b.channels().is_empty() && b.members().iter().any(|m| m.me)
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

    a.send(&chat(&a), "hello from ana").unwrap();
    until("b gets it", || texts(&b) == ["hello from ana"]).await;
    b.send(&chat(&b), "hi ana").unwrap();
    until("a gets the reply", || {
        texts(&a) == ["hello from ana", "hi ana"]
    })
    .await;

    let page = a.messages(&chat(&a), None, 10).unwrap();
    assert!(page.messages[0].mine);
    assert_eq!(page.messages[1].author.name, "kei");
    assert!(!page.messages[1].late);
}

#[tokio::test]
async fn messages_wait_for_you_while_you_are_offline() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    b.mark_read(&chat(&b)).unwrap();

    b.shutdown().await;
    until("a sees b go offline", || {
        a.members().iter().any(|m| m.name == "kei" && !m.online)
    })
    .await;
    a.send(&chat(&a), "sent while you were away").unwrap();
    let sent_at = a.messages(&chat(&a), None, 1).unwrap().messages[0].ts;

    // B comes back (same folder, so same identity and history) and catches up.
    let b = open(db.path()).await;
    until("b catches up", || texts(&b) == ["sent while you were away"]).await;

    let page = b.messages(&chat(&b), None, 10).unwrap();
    assert_eq!(
        page.messages[0].ts, sent_at,
        "keeps the time it was written"
    );
    assert_eq!(
        page.first_unread.as_deref(),
        Some(page.messages[0].id.as_str())
    );
    assert_eq!(b.unread_counts().unwrap().get(&chat(&b)), Some(&1));

    b.mark_read(&chat(&b)).unwrap();
    assert!(b.unread_counts().unwrap().is_empty());
    assert_eq!(b.messages(&chat(&b), None, 10).unwrap().first_unread, None);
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
    a.send(&chat(&a), "for mika").unwrap();
    until("b has it", || texts(&b) == ["for mika"]).await;
    a.shutdown().await; // the author is gone too

    let c = open(dc.path()).await;
    until("c gets ana's message from kei", || {
        texts(&c) == ["for mika"]
    })
    .await;
    let page = c.messages(&chat(&c), None, 10).unwrap();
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
    a.send(&chat(&a), "private").unwrap();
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
    assert!(a.send(&chat(&a), "   ").is_err());
    assert!(a.send(&chat(&a), &"x".repeat(4001)).is_err());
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

fn find(node: &Node, name: &str) -> Option<String> {
    node.channels()
        .into_iter()
        .find(|c| c.name == name)
        .map(|c| c.id)
}

fn names(node: &Node) -> Vec<String> {
    node.channels().into_iter().map(|c| c.name).collect()
}

/// Every byte WIRED keeps on disk for this node, to check nothing lingers.
fn disk_contains(dir: &Path, needle: &str) -> bool {
    std::fs::read_dir(dir).unwrap().any(|entry| {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap_or_default();
        bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
    })
}

#[tokio::test]
async fn admins_manage_channels() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    assert!(b.create_channel("games").is_err(), "members can't");
    let kei = b.id().to_string();
    assert!(
        b.set_admin(a.id(), false).is_err(),
        "only the owner hands out admin"
    );

    a.set_admin(&kei, true).unwrap();
    until("b is an admin", || {
        b.members().iter().any(|m| m.me && m.admin)
    })
    .await;
    let games = b.create_channel("games").unwrap().id;
    b.rename_channel(&chat(&b), "talk").unwrap();
    let voice = find(&b, "voice").unwrap();
    b.order_channels(&[games.clone(), voice, find(&b, "talk").unwrap()])
        .unwrap();
    until("a sees the changes", || {
        names(&a) == ["games", "voice", "talk"]
    })
    .await;
    assert!(b.delete_group().is_err(), "admins can't delete the group");

    a.set_admin(&kei, false).unwrap();
    until("b is a member again", || {
        b.members().iter().any(|m| m.me && !m.admin)
    })
    .await;
    assert!(b.rename_channel(&games, "nope").is_err());
}

#[tokio::test]
async fn deleting_a_channel_erases_it_everywhere() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let secret = a.create_channel("plans").unwrap().id;
    until("b sees plans", || find(&b, "plans").is_some()).await;
    b.send(&secret, "meet at the old station").unwrap();
    until("a gets it", || {
        a.messages(&secret, None, 10).unwrap().messages.len() == 1
    })
    .await;

    assert!(
        disk_contains(da.path(), "old station"),
        "the check itself works"
    );

    // B is offline when the channel is deleted.
    b.shutdown().await;
    until("a sees b go offline", || {
        a.members().iter().any(|m| m.name == "kei" && !m.online)
    })
    .await;
    a.delete_channel(&secret).unwrap();
    a.send(&chat(&a), "after").unwrap();
    assert!(a.messages(&secret, None, 10).unwrap().messages.is_empty());

    let b = open(db.path()).await;
    until("b catches up", || texts(&b) == ["after"]).await;
    until("b drops plans", || find(&b, "plans").is_none()).await;
    assert!(b.messages(&secret, None, 10).unwrap().messages.is_empty());
    assert!(a.delete_channel(&chat(&a)).is_err(), "keeps one channel");

    a.shutdown().await;
    b.shutdown().await;
    assert!(!disk_contains(da.path(), "old station"));
    assert!(!disk_contains(db.path(), "old station"));
}

#[tokio::test]
async fn deleting_the_group_reaches_members_who_were_offline() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    a.send(&chat(&a), "remember this").unwrap();
    until("b gets it", || texts(&b) == ["remember this"]).await;

    b.shutdown().await;
    until("a sees b go offline", || {
        a.members().iter().any(|m| m.name == "kei" && !m.online)
    })
    .await;
    a.delete_group().unwrap();
    assert!(a.status().group.is_none());
    assert_eq!(a.status().deleted_group.as_deref(), Some("friends"));

    let b = open(db.path()).await;
    until("b learns the group is gone", || b.status().group.is_none()).await;
    assert_eq!(b.status().deleted_group.as_deref(), Some("friends"));

    // Both can start over.
    a.create_group("new friends", "ana").unwrap();
    assert!(a.status().deleted_group.is_none());

    a.shutdown().await;
    b.shutdown().await;
    assert!(!disk_contains(da.path(), "remember this"));
    assert!(!disk_contains(db.path(), "remember this"));
}

// --- files -----------------------------------------------------------------------

fn file_state(node: &Node, hash: &str) -> Option<wired_core::node::FileState> {
    node.messages(&chat(node), None, 100)
        .unwrap()
        .messages
        .iter()
        .flat_map(|m| m.files.clone())
        .find(|f| f.hash == hash)
        .map(|f| f.state)
}

#[tokio::test]
async fn small_files_arrive_by_themselves() {
    use wired_core::node::FileState;
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let picture = b"\x89PNG not really a png, but bytes are bytes".to_vec();
    let sent = a
        .send_bytes(&chat(&a), "look", "shot.png", &picture, &[])
        .unwrap();
    let hash = sent.files[0].hash.clone();
    assert_eq!(sent.files[0].mime, "image/png");
    assert_eq!(sent.files[0].state, FileState::Ready);

    until("b downloads it", || {
        file_state(&b, &hash) == Some(FileState::Ready)
    })
    .await;
    assert_eq!(std::fs::read(b.file_path(&hash).unwrap()).unwrap(), picture);
}

#[tokio::test]
async fn big_files_wait_for_a_click_and_resume() {
    use wired_core::node::FileState;
    let (da, db, dc) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (a, b) = pair(&da, &db).await;
    // Over the auto-download size, and over the copy limit, so it's shared
    // straight from where it is.
    let size = wired_core::files::COPY_LIMIT + 3 * 1024 * 1024;
    let original = dc.path().join("movie.mkv");
    wired_core::files::write_test_file(&original, size, 42).unwrap();
    let sent = a
        .send_files(&chat(&a), "", vec![original.clone()], &[])
        .await
        .unwrap();
    let file = sent.files[0].clone();
    assert_eq!(file.size, size);
    assert_eq!(a.file_path(&file.hash).unwrap(), original, "not copied");

    until("b sees the message", || {
        file_state(&b, &file.hash).is_some()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        file_state(&b, &file.hash),
        Some(FileState::Remote),
        "not automatic"
    );

    // Pretend an earlier download stopped a third of the way through.
    let bytes = std::fs::read(&original).unwrap();
    std::fs::create_dir_all(db.path().join("files")).unwrap();
    std::fs::write(
        db.path().join("files").join(format!("{}.part", file.hash)),
        &bytes[..(size / 3) as usize],
    )
    .unwrap();

    b.download(&file.hash).unwrap();
    until("b finishes", || {
        file_state(&b, &file.hash) == Some(FileState::Ready)
    })
    .await;
    assert!(std::fs::read(b.file_path(&file.hash).unwrap()).unwrap() == bytes);
}

#[tokio::test]
async fn a_friend_passes_files_along_and_bad_bytes_are_refused() {
    use wired_core::node::FileState;
    let (da, db, dc) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (a, b) = pair(&da, &db).await;
    let doc = vec![7u8; 12 * 1024 * 1024]; // over the auto-download size
    let sent = a.send_bytes(&chat(&a), "", "notes.pdf", &doc, &[]).unwrap();
    let hash = sent.files[0].hash.clone();
    until("b sees it", || file_state(&b, &hash).is_some()).await;
    b.download(&hash).unwrap();
    until("b has it", || {
        file_state(&b, &hash) == Some(FileState::Ready)
    })
    .await;

    // C joins through B. A goes away.
    let invite = b.create_invite(24).await.unwrap();
    let c = open(dc.path()).await;
    c.join(&invite, "mika").unwrap();
    until("c is in", || !c.channels().is_empty()).await;
    until("c sees the file", || file_state(&c, &hash).is_some()).await;
    a.shutdown().await;

    // B's copy gets damaged on disk: C must refuse it.
    let b_copy = b.file_path(&hash).unwrap();
    let mut damaged = doc.clone();
    damaged[1000] = 8;
    std::fs::write(&b_copy, &damaged).unwrap();
    let mut events = c.subscribe();
    c.download(&hash).unwrap();
    let refused = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Ok(wired_core::NodeEvent::File { error: Some(e), .. }) = events.recv().await {
                break e;
            }
        }
    })
    .await
    .expect("c reports the bad download");
    assert!(refused.contains("didn't match"), "{refused}");
    assert_ne!(file_state(&c, &hash), Some(FileState::Ready));

    // Once B has the real file again, C gets it from B.
    std::fs::write(&b_copy, &doc).unwrap();
    until("c gets it from b", || {
        file_state(&c, &hash) == Some(FileState::Ready)
    })
    .await;
    assert!(std::fs::read(c.file_path(&hash).unwrap()).unwrap() == doc);
}

#[tokio::test]
async fn deleting_a_channel_erases_its_files() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let clips = a.create_channel("clips").unwrap().id;
    until("b sees clips", || find(&b, "clips").is_some()).await;
    let sent = a
        .send_bytes(&clips, "", "clip.mp4", b"tiny video", &[])
        .unwrap();
    let hash = sent.files[0].hash.clone();
    until("b downloads it", || b.file_path(&hash).is_some()).await;
    a.delete_channel(&clips).unwrap();
    until("b drops clips", || find(&b, "clips").is_none()).await;
    until("the file goes too", || {
        b.file_path(&hash).is_none() && a.file_path(&hash).is_none()
    })
    .await;
    a.shutdown().await;
    b.shutdown().await;
    for dir in [da.path(), db.path()] {
        assert!(!disk_contains(dir, "tiny video"));
        assert!(!disk_contains(dir, "clip.mp4"), "not even its name");
    }
}

#[tokio::test]
async fn deleting_a_message_erases_files_nothing_else_uses() {
    let (da, db, elsewhere) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (a, b) = pair(&da, &db).await;
    let original = elsewhere.path().join("trip.png");
    std::fs::write(&original, b"the only trip").unwrap();
    let path = vec![original.clone()];
    let first = a.send_files(&chat(&a), "", path, &[]).await.unwrap();
    let again = b.send_bytes(&chat(&b), "", "copy.png", b"the only trip", &[]);
    let again = again.unwrap();
    let hash = first.files[0].hash.clone();
    assert_eq!(hash, again.files[0].hash);
    until("both have both", || {
        texts(&a).len() == 2 && texts(&b).len() == 2 && b.file_path(&hash).is_some()
    })
    .await;
    let saved = elsewhere.path().join("saved.png");
    wired_core::files::export(&b.file_path(&hash).unwrap(), &saved).unwrap();

    // Another message still has the same file, so it stays.
    a.delete_message(&first.id).unwrap();
    until("b loses the message", || texts(&b).len() == 1).await;
    assert!(a.file_path(&hash).is_some() && b.file_path(&hash).is_some());

    b.delete_message(&again.id).unwrap();
    until("now it goes, for both", || {
        a.file_path(&hash).is_none() && b.file_path(&hash).is_none()
    })
    .await;
    // The sender's original and what someone saved are theirs.
    assert!(original.exists() && saved.exists());
}

#[tokio::test]
async fn deleting_a_group_erases_its_files() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let sent = a.send_bytes(&chat(&a), "", "x.png", b"group picture", &[]);
    let hash = sent.unwrap().files[0].hash.clone();
    until("b downloads it", || b.file_path(&hash).is_some()).await;
    a.delete_group().unwrap();
    until("b learns", || b.status().group.is_none()).await;
    for node in [&a, &b] {
        assert_eq!(std::fs::read_dir(node.files_dir()).unwrap().count(), 0);
    }
}

#[tokio::test]
async fn leftovers_from_before_are_cleaned_on_startup() {
    let dir = TempDir::new().unwrap();
    let a = open(dir.path()).await;
    a.create_group("friends", "ana").unwrap();
    let kept = a.send_bytes(&chat(&a), "", "keep.png", b"keep me", &[]);
    let kept = kept.unwrap().files[0].hash.clone();
    let clips = a.create_channel("clips").unwrap().id;
    let gone = a.send_bytes(&clips, "", "old.png", b"left behind", &[]);
    let gone = gone.unwrap().files[0].hash.clone();
    let files = a.files_dir();
    a.delete_channel(&clips).unwrap();
    a.shutdown().await;
    // What 0.10 did: the file and its note stayed.
    std::fs::write(files.join(&gone), b"left behind").unwrap();
    let note = format!(
        r#"{{"file":{{"hash":"{gone}","name":"old.png","size":11,"mime":"image/png"}},"author":"x"}}"#
    );
    wired_core::store::Store::open(&dir.path().join("wired.db"))
        .unwrap()
        .set(&format!("fileref:{gone}"), &note)
        .unwrap();
    std::fs::write(files.join("notes.txt"), b"not WIRED's").unwrap();

    let a = open(dir.path()).await;
    assert!(a.file_path(&gone).is_none());
    assert!(a.file_path(&kept).is_some());
    assert!(files.join("notes.txt").exists());
}

#[tokio::test]
async fn strangers_get_no_files() {
    let da = TempDir::new().unwrap();
    let a = open(da.path()).await;
    let group = a.create_group("friends", "ana").unwrap().id;
    let sent = a
        .send_bytes(&chat(&a), "", "secret.txt", b"top secret", &[])
        .unwrap();

    // Someone outside the group who knows the address, the group and the hash.
    let stranger = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap();
    let conn = stranger
        .connect(a.addr(), wired_core::files::ALPN_FILES)
        .await
        .unwrap();
    let got = async {
        let (mut send, mut recv) = conn.open_bi().await?;
        let request = serde_json::to_vec(&serde_json::json!({
            "group": group, "hash": sent.files[0].hash, "offset": 0
        }))?;
        send.write_all(&(request.len() as u32).to_be_bytes())
            .await?;
        send.write_all(&request).await?;
        send.finish()?;
        anyhow::Ok(recv.read_to_end(1 << 20).await?)
    }
    .await;
    // Either refused outright, or answered without the file.
    if let Ok(bytes) = got {
        assert!(!bytes.windows(10).any(|w| w == b"top secret"));
    }
}

// --- voice -----------------------------------------------------------------------

#[tokio::test]
async fn voice_reaches_people_in_the_same_channel() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let voice = find(&a, "voice").expect("new groups have a voice channel");
    assert!(
        a.voice_join(&chat(&a)).is_err(),
        "text channels aren't for voice"
    );
    let mut heard = b.voice_packets();

    a.voice_join(&voice).unwrap();
    b.voice_join(&voice).unwrap();
    until("both see each other in voice", || {
        a.voice_state().members.len() == 2 && b.voice_state().members.len() == 2
    })
    .await;

    // Datagrams can be lost, so send a few and expect most to arrive.
    for i in 0..20u8 {
        a.send_voice(bytes::Bytes::from(vec![i; 80]));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut got = 0;
    while let Ok(Some(packet)) =
        tokio::time::timeout(Duration::from_millis(500), heard.recv()).await
    {
        assert_eq!(packet.from, a.id());
        assert_eq!(packet.data.len(), 80);
        got += 1;
    }
    assert!(got >= 15, "only {got} of 20 arrived");

    // Muted: nothing goes out, and the others see it.
    a.voice_set(true, false);
    until("b sees a muted", || {
        b.voice_state().members.iter().any(|m| !m.me && m.muted)
    })
    .await;
    a.send_voice(bytes::Bytes::from_static(b"secret"));
    assert!(
        tokio::time::timeout(Duration::from_millis(300), heard.recv())
            .await
            .is_err()
    );

    // An app's sound still goes out, once we say we share it.
    a.send_shared(1, &[7; 60]);
    a.voice_share(Some("TIDAL\n")).unwrap();
    until("b sees what a shares", || {
        let members = b.voice_state().members;
        members
            .iter()
            .any(|m| m.sharing.as_deref() == Some("TIDAL"))
    })
    .await;
    for i in 0..10 {
        a.send_shared(300 + i, &[7; 60]);
    }
    let packet = heard.recv().await.unwrap();
    assert_eq!(packet.sound, wired_core::node::Sound::App);
    assert!(packet.data.len() == 62 && packet.data[0] == 1);
    a.voice_share(None).unwrap();
    until("b sees it stopped", || {
        b.voice_state().members.iter().all(|m| m.sharing.is_none())
    })
    .await;
    while heard.try_recv().is_ok() {}

    // In another voice channel: not heard either.
    a.voice_set(false, false);
    let other = a.create_channel_of_kind("lounge", true).unwrap().id;
    until("b sees lounge", || find(&b, "lounge").is_some()).await;
    a.voice_join(&other).unwrap();
    until("b sees a move", || {
        b.voice_state()
            .members
            .iter()
            .any(|m| !m.me && m.channel == other)
    })
    .await;
    a.send_voice(bytes::Bytes::from_static(b"elsewhere"));
    assert!(
        tokio::time::timeout(Duration::from_millis(300), heard.recv())
            .await
            .is_err()
    );

    // Leaving clears it for everyone.
    a.voice_leave();
    until("b sees a leave", || b.voice_state().members.len() == 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn someone_who_just_joined_sees_who_is_already_talking() {
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = open(a_dir.path()).await;
    a.create_group("friends", "ana").unwrap();
    let voice = a.channels().into_iter().find(|c| c.voice).unwrap().id;
    // Ana is already in voice before kei is even in the group.
    a.voice_join(&voice).unwrap();

    let invite = a.create_invite(24).await.unwrap();
    let b = open(b_dir.path()).await;
    b.join(&invite, "kei").unwrap();
    until("kei sees ana in voice", || {
        b.voice_state()
            .members
            .iter()
            .any(|m| m.name == "ana" && m.channel == voice)
    })
    .await;

    b.voice_join(&voice).unwrap();
    until("ana sees kei in voice", || {
        a.voice_state()
            .members
            .iter()
            .any(|m| m.name == "kei" && m.channel == voice)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn members_show_when_they_joined() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let kei = a.members().into_iter().find(|m| m.name == "kei").unwrap();
    assert!(kei.joined.is_some());
    let ana = b.members().into_iter().find(|m| m.name == "ana").unwrap();
    assert!(
        ana.joined.unwrap() <= kei.joined.unwrap(),
        "the owner joined first"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn replies_quote_the_messages_they_answer() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let first = a.send(&chat(&a), "who's up for a match tonight?").unwrap();
    let second = a.send(&chat(&a), "bring snacks").unwrap();
    until("kei has both", || {
        b.messages(&chat(&b), None, 50).unwrap().messages.len() >= 2
    })
    .await;

    // One reply can answer several messages, each only once.
    let ids = vec![first.id.clone(), second.id.clone(), first.id.clone()];
    let reply = b.send_reply(&chat(&b), "me, and yes", &ids).unwrap();
    assert_eq!(reply.replies.len(), 2);
    assert_eq!(reply.replies[0].author.as_ref().unwrap().name, "ana");
    assert_eq!(reply.replies[0].text, "who's up for a match tonight?");

    until("ana sees the reply with its quotes", || {
        a.messages(&chat(&a), None, 50)
            .unwrap()
            .messages
            .iter()
            .any(|m| {
                m.text == "me, and yes"
                    && m.replies.len() == 2
                    && m.replies[1].text == "bring snacks"
            })
    })
    .await;

    // Too many, or a message that doesn't exist here, is refused.
    let many: Vec<String> = (0..6).map(|i| format!("{i:064}")).collect();
    assert!(b.send_reply(&chat(&b), "x", &many).is_err());
    assert!(
        b.send_reply(&chat(&b), "x", &[format!("{:064}", 7)])
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mentions_are_found_by_name() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let sent = b.send(&chat(&b), "@ANA look at this").unwrap();
    assert!(!sent.mentions_me, "kei didn't mention kei");
    assert_eq!(sent.mentions.len(), 1);
    b.send(&chat(&b), "@anabel isn't ana, and neither is email@ana")
        .unwrap();
    until("ana got both", || {
        a.messages(&chat(&a), None, 50).unwrap().messages.len() >= 2
    })
    .await;
    let got = a.messages(&chat(&a), None, 50).unwrap().messages;
    let look = got.iter().find(|m| m.text.starts_with("@ANA")).unwrap();
    assert!(look.mentions_me);
    let other = got.iter().find(|m| m.text.starts_with("@anabel")).unwrap();
    assert!(!other.mentions_me);
}

/// A tiny real PNG (1×1).
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[tokio::test]
async fn profile_pictures_reach_everyone_by_themselves() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;

    assert!(a.set_avatar(b"not a picture at all").is_err());
    assert!(a.set_avatar(&vec![0u8; 600 * 1024]).is_err());

    a.set_avatar(PNG).unwrap();
    let mine = a.members().into_iter().find(|m| m.me).unwrap().avatar;
    assert!(mine.is_some(), "your own picture shows right away");

    until("kei has ana's picture", || {
        b.members()
            .iter()
            .any(|m| m.name == "ana" && m.avatar == mine)
    })
    .await;
    assert!(b.file_path(mine.as_ref().unwrap()).is_some());

    a.remove_avatar().unwrap();
    until("the picture is gone for kei", || {
        b.members()
            .iter()
            .any(|m| m.name == "ana" && m.avatar.is_none())
    })
    .await;
}

#[tokio::test]
async fn typing_reaches_the_others() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let mut events = b.subscribe();
    a.typing(&chat(&a));
    let got = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(wired_core::NodeEvent::Typing { channel, member }) = events.recv().await {
                return (channel, member);
            }
        }
    })
    .await
    .expect("kei hears ana typing");
    assert_eq!(got, (chat(&b), a.id().to_string()));
}

#[tokio::test]
async fn edits_reach_everyone_and_only_the_author_can_make_them() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let sent = a.send(&chat(&a), "helo").unwrap();
    until("b gets it", || texts(&b) == ["helo"]).await;

    assert!(b.edit_message(&sent.id, "hacked").is_err());
    assert!(a.edit_message(&sent.id, "   ").is_err());
    let answer = b
        .send_reply(&chat(&b), "hi", std::slice::from_ref(&sent.id))
        .unwrap();
    a.edit_message(&sent.id, "hello").unwrap();
    a.edit_message(&sent.id, "hello @kei").unwrap();
    until("b sees the last edit", || {
        texts(&b).first().is_some_and(|t| t == "hello @kei")
    })
    .await;
    let page = b.messages(&chat(&b), None, 10).unwrap().messages;
    assert!(page[0].edited.is_some());
    assert!(page[0].mentions_me);
    // The quote in the answer follows.
    let quote = &page.iter().find(|m| m.id == answer.id).unwrap().replies[0];
    assert_eq!(quote.text, "hello @kei");
}

#[tokio::test]
async fn deleted_messages_are_erased_everywhere_even_for_newcomers() {
    let (da, db, dc) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (a, b) = pair(&da, &db).await;
    let gone = a.send(&chat(&a), "regret-one").unwrap();
    a.edit_message(&gone.id, "regret-two").unwrap();
    a.send(&chat(&a), "stays").unwrap();
    until("b has both", || texts(&b) == ["regret-two", "stays"]).await;

    assert!(b.delete_message(&gone.id).is_err());
    a.delete_message(&gone.id).unwrap();
    until("b loses it", || texts(&b) == ["stays"]).await;
    assert!(a.edit_message(&gone.id, "back").is_err());

    // Someone new gets the rest, and nothing of the deleted one.
    let invite = b.create_invite(24).await.unwrap();
    let c = open(dc.path()).await;
    c.join(&invite, "mika").unwrap();
    until("c catches up", || {
        !c.channels().is_empty() && texts(&c) == ["stays"]
    })
    .await;
    a.send(&chat(&a), "still talking").unwrap();
    until("c keeps up", || texts(&c) == ["stays", "still talking"]).await;

    a.shutdown().await;
    b.shutdown().await;
    c.shutdown().await;
    for dir in [da.path(), db.path(), dc.path()] {
        assert!(!disk_contains(dir, "regret-one"), "{}", dir.display());
        assert!(!disk_contains(dir, "regret-two"), "{}", dir.display());
    }
}

#[tokio::test]
async fn a_deletion_reaches_someone_who_was_offline() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let gone = a.send(&chat(&a), "oops").unwrap();
    until("b gets it", || texts(&b) == ["oops"]).await;
    b.shutdown().await;
    a.delete_message(&gone.id).unwrap();
    a.send(&chat(&a), "after").unwrap();
    let b = open(db.path()).await;
    until("b catches up", || texts(&b) == ["after"]).await;
}

#[tokio::test]
async fn anyone_can_pin_and_unpin() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let one = a.send(&chat(&a), "one").unwrap();
    let two = a.send(&chat(&a), "two").unwrap();
    until("b has them", || texts(&b).len() == 2).await;

    let pins = |n: &Node| -> Vec<String> {
        n.pinned(&chat(n))
            .unwrap()
            .into_iter()
            .map(|m| m.text)
            .collect()
    };
    b.pin_message(&one.id, true).unwrap();
    until("a sees the pin", || pins(&a) == ["one"]).await;
    a.pin_message(&two.id, true).unwrap();
    until("latest pin first", || pins(&b) == ["two", "one"]).await;
    a.pin_message(&one.id, false).unwrap();
    until("unpinned for both", || pins(&b) == ["two"]).await;
    a.delete_message(&two.id).unwrap();
    until("a deleted message isn't pinned", || pins(&b).is_empty()).await;
}

fn keep(auto: wired_core::AutoDownload, limit: Option<u64>) -> wired_core::FileSettings {
    wired_core::FileSettings { auto, limit }
}

#[tokio::test]
async fn each_person_chooses_what_downloads_by_itself() {
    use wired_core::{AutoDownload, node::FileState};
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    b.set_file_settings(keep(AutoDownload::Pictures, None))
        .unwrap();
    let send = |name: &str, bytes: &[u8]| {
        let sent = a.send_bytes(&chat(&a), "", name, bytes, &[]).unwrap();
        sent.files[0].hash.clone()
    };
    let text = send("notes.txt", b"some notes");
    let picture = send("cat.png", b"a cat");
    until("the picture arrives", || b.file_path(&picture).is_some()).await;
    assert_eq!(file_state(&b, &text), Some(FileState::Remote));

    b.set_file_settings(keep(AutoDownload::Nothing, None))
        .unwrap();
    let dog = send("dog.png", b"a dog");
    a.send(&chat(&a), "sent").unwrap();
    until("b is up to date", || {
        texts(&b).last().is_some_and(|t| t == "sent")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(file_state(&b, &dog), Some(FileState::Remote));
    // Asking still works, and the choice survives a restart.
    b.download(&dog).unwrap();
    until("it comes when asked", || b.file_path(&dog).is_some()).await;
    b.shutdown().await;
    let b = open(db.path()).await;
    assert_eq!(b.file_settings().auto, AutoDownload::Nothing);
}

#[tokio::test]
async fn old_downloads_make_room_but_sent_files_stay() {
    use wired_core::{AutoDownload, node::FileState};
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    b.set_file_settings(keep(AutoDownload::Small, Some(2500)))
        .unwrap();
    let mine = b.send_bytes(&chat(&b), "", "mine.bin", &[9; 5000], &[]);
    let mine = mine.unwrap().files[0].hash.clone();

    let mut sent = Vec::new();
    for n in 1..=3u8 {
        let file = a.send_bytes(&chat(&a), "", "f.bin", &[n; 1000], &[]);
        let hash = file.unwrap().files[0].hash.clone();
        until("it arrives", || b.file_path(&hash).is_some()).await;
        sent.push(hash);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    until("the oldest makes room", || b.file_path(&sent[0]).is_none()).await;
    assert_eq!(file_state(&b, &sent[0]), Some(FileState::Remote));
    assert!(b.file_path(&sent[1]).is_some() && b.file_path(&sent[2]).is_some());
    assert!(b.file_path(&mine).is_some());
    assert_eq!(b.storage().downloads, 2000);
    assert_eq!(b.storage().sent, 5000);

    // Something bigger than the whole limit stays, and pushes nothing out.
    let big = a.send_bytes(&chat(&a), "", "big.bin", &[7; 4000], &[]);
    let big = big.unwrap().files[0].hash.clone();
    until("the big one arrives", || b.file_path(&big).is_some()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(b.file_path(&big).is_some() && b.file_path(&sent[1]).is_some());

    // The removed one can come back.
    b.download(&sent[0]).unwrap();
    until("it downloads again", || b.file_path(&sent[0]).is_some()).await;

    b.clear_downloads();
    assert_eq!(b.storage().downloads, 0);
    assert!(b.file_path(&mine).is_some());
}

#[tokio::test]
async fn a_full_folder_from_before_the_limit_is_left_alone() {
    let dir = TempDir::new().unwrap();
    let a = open(dir.path()).await;
    let files = a.files_dir();
    a.shutdown().await;
    // Takes no real space: only its size matters.
    let big = std::fs::File::create(files.join("a".repeat(64))).unwrap();
    big.set_len(3 * 1024 * 1024 * 1024).unwrap();
    let a = open(dir.path()).await;
    assert_eq!(a.file_settings().limit, None);
}

fn found(node: &Node, query: &str, channel: Option<&str>) -> Vec<String> {
    node.search(query, channel)
        .unwrap()
        .messages
        .into_iter()
        .map(|m| m.text)
        .collect()
}

#[tokio::test]
async fn search_finds_messages_as_they_are_now() {
    let da = TempDir::new().unwrap();
    let a = open(da.path()).await;
    a.create_group("friends", "ana").unwrap();
    let music = a.create_channel("music").unwrap().id;
    let chat = chat(&a);
    a.send(&chat, "O café da manhã").unwrap();
    a.send(&music, "a song about CAFE mornings").unwrap();
    let edited = a.send(&chat, "meet at nine").unwrap();
    a.edit_message(&edited.id, "meet at ten").unwrap();
    let gone = a.send(&chat, "cafe secret").unwrap();
    a.delete_message(&gone.id).unwrap();

    // Newest first, whatever the case or accents, in one channel or all.
    assert_eq!(
        found(&a, "cafe", None),
        ["a song about CAFE mornings", "O café da manhã"]
    );
    assert_eq!(found(&a, "CAFÉ", Some(&chat)), ["O café da manhã"]);
    // Every word counts, in any order.
    assert_eq!(found(&a, "manha cafe", None), ["O café da manhã"]);
    assert!(found(&a, "cafe nine", None).is_empty());
    // The edited text, not the old one.
    assert!(found(&a, "nine", None).is_empty());
    assert_eq!(found(&a, "ten", None), ["meet at ten"]);
    assert!(found(&a, "  ", None).is_empty());

    for i in 0..60 {
        a.send(&chat, &format!("spam {i}")).unwrap();
    }
    let many = a.search("spam", None).unwrap();
    assert!(many.more);
    assert_eq!(many.messages.len(), 50);
    assert_eq!(many.messages[0].text, "spam 59");
}

/// Someone else joins the group `host` is in.
async fn joins(host: &Node, dir: &TempDir, name: &str) -> Node {
    let node = open(dir.path()).await;
    node.join(&host.create_invite(24).await.unwrap(), name)
        .unwrap();
    until("they finish joining", || {
        !node.channels().is_empty() && node.members().iter().any(|m| m.me)
    })
    .await;
    node
}

#[tokio::test]
async fn removing_someone_erases_the_group_for_them_only() {
    let (da, db, dc) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (a, b) = pair(&da, &db).await;
    let c = joins(&a, &dc, "mika").await;
    until("all three are connected", || {
        [&a, &b, &c].iter().all(|n| n.connected().len() == 2)
    })
    .await;
    b.send(&chat(&b), "kei was here").unwrap();
    until("everyone has it", || {
        texts(&a) == ["kei was here"] && texts(&c) == ["kei was here"]
    })
    .await;
    let (ana, kei) = (a.id().to_string(), b.id().to_string());

    assert!(c.remove_member(&kei).is_err(), "members can't");
    assert!(a.remove_member(&ana).is_err(), "not yourself");
    a.set_admin(c.id(), true).unwrap();
    until("c is an admin", || {
        c.members().iter().any(|m| m.me && m.admin)
    })
    .await;
    assert!(c.remove_member(&ana).is_err(), "never the owner");
    c.remove_member(&kei).unwrap();
    // Written right after: b must not get it.
    c.send(&chat(&c), "just us now").unwrap();

    until("b is out", || b.status().group.is_none()).await;
    assert_eq!(b.status().removed_from.as_deref(), Some("friends"));
    until("a knows", || a.members().len() == 2).await;
    for node in [&a, &c] {
        until("the message stays", || {
            texts(node) == ["kei was here", "just us now"]
        })
        .await;
        let page = node.messages(&chat(node), None, 10).unwrap();
        assert_eq!(page.messages[0].author.name, "kei");
        until("nobody talks to b", || !node.connected().contains(&kei)).await;
    }
    b.shutdown().await;
    assert!(!disk_contains(db.path(), "kei was here"));
    assert!(!disk_contains(db.path(), "just us now"));
}

#[tokio::test]
async fn someone_removed_while_offline_finds_out_and_can_come_back() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let a = open(da.path()).await;
    a.create_group("friends", "ana").unwrap();
    let first = a.create_invite(24).await.unwrap();
    let b = open(db.path()).await;
    b.join(&first, "kei").unwrap();
    until("b is in", || {
        !b.channels().is_empty() && b.members().iter().any(|m| m.me)
    })
    .await;
    b.send(&chat(&b), "before").unwrap();
    until("a has it", || texts(&a) == ["before"]).await;
    let kei = b.id().to_string();

    b.shutdown().await;
    until("b is offline", || a.connected().is_empty()).await;
    a.remove_member(&kei).unwrap();
    assert_eq!(a.members().len(), 1);
    a.send(&chat(&a), "while you were out").unwrap();

    let b = open(db.path()).await;
    until("b finds out", || b.status().removed_from.is_some()).await;
    assert!(b.status().group.is_none());

    // The invite they came with is no way back, and they're told so.
    b.join(&first, "kei").unwrap();
    until("b is refused", || b.status().removed_from.is_some()).await;
    assert_eq!(a.members().len(), 1);

    // A new one is, and the history is there again, theirs too.
    let fresh = a.create_invite(24).await.unwrap();
    b.join(&fresh, "kei again").unwrap();
    until("b is back", || {
        !b.channels().is_empty() && texts(&b) == ["before", "while you were out"]
    })
    .await;
    assert!(b.status().removed_from.is_none());
    until("a sees b", || {
        a.members().iter().any(|m| m.name == "kei again")
    })
    .await;
    b.send(&chat(&b), "I'm back").unwrap();
    until("a gets it", || {
        texts(&a) == ["before", "while you were out", "I'm back"]
    })
    .await;

    // And it holds after a restart.
    b.shutdown().await;
    let b = open(db.path()).await;
    until("connected", || !b.connected().is_empty()).await;
    a.send(&chat(&a), "good").unwrap();
    until("b still gets messages", || {
        texts(&b).last().is_some_and(|t| t == "good")
    })
    .await;
}

fn session(node: &Node) -> Option<String> {
    node.status().group.and_then(|g| g.anonymous)
}

#[tokio::test]
async fn anonymity_mode_erases_what_was_sent_in_it() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    let kept = a.send(&chat(&a), "ordinary before").unwrap();
    assert!(b.set_anonymous(true).is_err(), "only the owner");
    a.set_anonymous(true).unwrap();
    until("b sees it's on", || session(&b).is_some()).await;
    assert_eq!(session(&a), session(&b));

    // Text, an edit, a pin, a deletion and a file, from both sides.
    let first = a.send(&chat(&a), "whisper one").unwrap();
    assert_eq!(first.session, session(&a));
    a.edit_message(&first.id, "whisper changed").unwrap();
    until("b has the edit", || {
        texts(&b).contains(&"whisper changed".to_string())
    })
    .await;
    b.pin_message(&first.id, true).unwrap();
    let gone = b.send(&chat(&b), "whisper regret").unwrap();
    b.delete_message(&gone.id).unwrap();
    let sent = b.send_bytes(&chat(&b), "", "whisper.png", b"secret picture", &[]);
    let hash = sent.unwrap().files[0].hash.clone();
    until("a has the file", || a.file(&hash).is_some()).await;
    // Pinning an ordinary message isn't part of it.
    a.pin_message(&kept.id, true).unwrap();

    a.set_anonymous(false).unwrap();
    for node in [&a, &b] {
        until("only the ordinary message is left", || {
            session(node).is_none() && texts(node) == ["ordinary before"]
        })
        .await;
        assert!(node.file(&hash).is_none());
        until("its pin stays", || {
            node.pinned(&chat(node)).unwrap().len() == 1
        })
        .await;
    }
    // Everyday chat goes on, also with what's still to sync.
    b.send(&chat(&b), "ordinary after").unwrap();
    until("a gets it", || {
        texts(&a) == ["ordinary before", "ordinary after"]
    })
    .await;

    // Someone new gets none of it, and doesn't miss anything either.
    let dc = TempDir::new().unwrap();
    let c = joins(&a, &dc, "mika").await;
    until("c has the rest", || {
        texts(&c) == ["ordinary before", "ordinary after"]
    })
    .await;

    for (node, dir) in [(a, &da), (b, &db), (c, &dc)] {
        node.shutdown().await;
        for word in ["whisper", "secret picture", &first.id, &gone.id, &hash] {
            assert!(!disk_contains(dir.path(), word), "{word} is still there");
        }
        // Nor when the mode was on, or when any of it was sent or arrived.
        let mut checked = 0;
        for file in walk(dir.path()) {
            if file.extension().is_none_or(|e| e != "db") {
                continue;
            }
            let db = rusqlite::Connection::open(&file).unwrap();
            let mut rows = db
                .prepare(
                    "SELECT kind, ts, received_at, payload FROM events
                     WHERE kind = 'anonymous' OR session IS NOT NULL",
                )
                .unwrap();
            let rows = rows.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            });
            for row in rows.unwrap() {
                let (kind, ts, received_at, payload) = row.unwrap();
                assert_eq!((ts, received_at), (0, 0), "{kind}");
                assert!(payload.is_empty() || payload.contains("\"ts\":0,"));
                checked += 1;
            }
        }
        assert!(checked >= 4, "only {checked} rows");
    }
}

#[tokio::test]
async fn anonymity_mode_ending_reaches_someone_who_was_offline() {
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    a.set_anonymous(true).unwrap();
    until("b sees it's on", || session(&b).is_some()).await;
    a.send(&chat(&a), "whisper").unwrap();
    until("b has it", || texts(&b) == ["whisper"]).await;

    b.shutdown().await;
    until("b is offline", || a.connected().is_empty()).await;
    a.send(&chat(&a), "whisper two").unwrap();
    a.set_anonymous(false).unwrap();
    // A new session doesn't bring the old one back, or erase early.
    a.set_anonymous(true).unwrap();
    a.send(&chat(&a), "whisper three").unwrap();

    let b = open(db.path()).await;
    until("b catches up", || texts(&b) == ["whisper three"]).await;
    assert_eq!(session(&a), session(&b));

    // Written while offline, not knowing it's over: gone on both sides.
    a.shutdown().await;
    until("a is offline", || b.connected().is_empty()).await;
    b.send(&chat(&b), "whisper four").unwrap();
    let a = open(da.path()).await;
    a.set_anonymous(false).unwrap();
    assert!(texts(&a).is_empty());
    until("b erases its own", || {
        session(&b).is_none() && texts(&b).is_empty()
    })
    .await;
    a.send(&chat(&a), "ordinary").unwrap();
    until("b gets it", || texts(&b) == ["ordinary"]).await;
    assert_eq!(texts(&a), ["ordinary"]);
    a.shutdown().await;
    b.shutdown().await;
    assert!(!disk_contains(da.path(), "whisper") && !disk_contains(db.path(), "whisper"));
}

#[tokio::test]
async fn files_sent_in_anonymity_mode_stay_off_disk() {
    use wired_core::node::FileState;
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (a, b) = pair(&da, &db).await;
    a.set_anonymous(true).unwrap();
    until("b sees it's on", || session(&b).is_some()).await;

    // A small file auto-downloads into memory; both sides keep it there.
    let picture = vec![7u8; 64 * 1024];
    let sent = b
        .send_bytes(&chat(&b), "secret shot", "shot.png", &picture, &[])
        .unwrap();
    let hash = sent.files[0].hash.clone();
    until("a gets it", || {
        file_state(&a, &hash) == Some(FileState::Ready)
    })
    .await;
    // In memory for both, and nothing readable on disk.
    for node in [&a, &b] {
        assert!(node.file(&hash).is_some());
        assert!(node.is_secret(&hash));
        assert!(node.file_path(&hash).is_none(), "not on disk");
    }
    // Reading it back works (previews, copying).
    let got = a.file(&hash).unwrap();
    assert_eq!(got.size().unwrap(), picture.len() as u64);

    let saved = TempDir::new().unwrap();
    got.save(&saved.path().join("mine.png")).unwrap();
    assert_eq!(
        std::fs::read(saved.path().join("mine.png")).unwrap(),
        picture
    );

    // One from disk goes to memory too, whatever its size, up to the limit.
    let big = saved.path().join("big.bin");
    wired_core::files::write_test_file(&big, 30 * 1024 * 1024, 9).unwrap();
    let channel = chat(&a);
    let sent = a.send_files(&channel, "", vec![big.clone()], &[]).await;
    let big_hash = sent.unwrap().files[0].hash.clone();
    until("b knows of it", || file_state(&b, &big_hash).is_some()).await;
    b.download(&big_hash).unwrap();
    until("b gets it", || {
        file_state(&b, &big_hash) == Some(FileState::Ready)
    })
    .await;
    std::fs::remove_file(&big).unwrap();
    for node in [&a, &b] {
        assert!(node.file(&big_hash).is_some() && node.file_path(&big_hash).is_none());
        assert_eq!(std::fs::read_dir(node.files_dir()).unwrap().count(), 0);
    }
    let huge = std::fs::File::create(&big).unwrap();
    huge.set_len(100 * 1024 * 1024 + 1).unwrap();
    let refused = a.send_files(&channel, "", vec![big], &[]).await;
    assert!(refused.unwrap_err().to_string().contains("over 100 MB"));

    // Turning the mode off erases it from memory everywhere.
    a.set_anonymous(false).unwrap();
    for node in [&a, &b] {
        until("gone", || {
            node.file(&hash).is_none() && session(node).is_none()
        })
        .await;
    }
    a.shutdown().await;
    b.shutdown().await;
    assert!(!disk_contains(da.path(), "shot.png") && !disk_contains(db.path(), "shot.png"));
    // The raw bytes never touched either disk.
    for dir in [da.path(), db.path()] {
        for entry in walk(dir) {
            let bytes = std::fs::read(&entry).unwrap_or_default();
            assert!(
                !bytes.windows(16).any(|w| w == [7u8; 16]),
                "file bytes found in {}",
                entry.display()
            );
        }
    }
}

/// Every file under `dir`, recursively.
fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push(path);
            }
        }
    }
    out
}

#[tokio::test]
async fn a_shared_screen_reaches_only_who_watches() {
    use wired_core::node::{ScreenInfo, Sound};
    let (da, db, dc) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (a, b) = pair(&da, &db).await;
    let c = joins(&a, &dc, "mika").await;
    let voice = find(&a, "voice").unwrap();
    until("c has the channels", || find(&c, "voice").is_some()).await;
    assert!(a.screen_share(Some(ScreenInfo { sound: true })).is_err());
    for node in [&a, &b, &c] {
        node.voice_join(&voice).unwrap();
    }
    until("all in the call", || {
        [&a, &b, &c]
            .iter()
            .all(|n| n.voice_state().members.len() == 3)
    })
    .await;
    assert!(b.watch(a.id()).is_err(), "not shared yet");
    a.screen_share(Some(ScreenInfo { sound: true })).unwrap();
    let shows = |n: &Node| {
        let members = n.voice_state().members;
        members.iter().any(|m| m.id == a.id() && m.screen.is_some())
    };
    until("both can watch", || shows(&b) && shows(&c)).await;
    assert_eq!(a.screen_watching().viewers, 0);

    let mut heard = (b.voice_packets(), c.voice_packets());
    let mut frames = b.watch(a.id()).unwrap();
    until("b watches", || a.screen_watching().viewers == 1).await;
    assert!(a.screen_watching().needs_key);

    // Frames before a keyframe are of no use to a new viewer.
    a.send_screen(false, 0, vec![9; 10].into());
    for i in 0..60u64 {
        a.send_screen(i % 20 == 0, i * 1000, vec![i as u8; 20_000].into());
        a.send_screen_sound(i as u16, &[1; 100]);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    for i in 0..60u64 {
        let frame = tokio::time::timeout(Duration::from_secs(5), frames.recv()).await;
        let frame = frame.unwrap().unwrap();
        assert_eq!((frame.key, frame.at), (i % 20 == 0, i * 1000));
        assert_eq!(frame.data, vec![i as u8; 20_000]);
    }
    let packet = heard.0.recv().await.unwrap();
    assert_eq!(packet.sound, Sound::Screen);
    assert!(heard.1.try_recv().is_err(), "c isn't watching");
    until("a knows b got it all", || {
        let now = a.screen_watching();
        now.behind.is_zero() && !now.needs_key
    })
    .await;

    // A viewer that stops reading doesn't pile up: they skip ahead.
    let sent = std::cell::Cell::new(60u64);
    until("b falls behind", || {
        a.send_screen(
            sent.get().is_multiple_of(20),
            sent.get() * 1000,
            vec![1; 100_000].into(),
        );
        sent.set(sent.get() + 1);
        a.screen_watching().needs_key
    })
    .await;
    let catch_up = async {
        loop {
            a.send_screen(true, 7_000_000, vec![7; 100].into());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::select! {
        _ = catch_up => unreachable!(),
        found = async {
            while let Some(f) = frames.recv().await {
                if f.at == 7_000_000 { return true; }
            }
            false
        } => assert!(found),
    }

    // Stopping ends it on their side.
    a.screen_share(None).unwrap();
    let end = tokio::time::timeout(Duration::from_secs(5), async {
        while frames.recv().await.is_some() {}
    });
    end.await.expect("the frames end");
    assert!(b.watching().is_none());
}
