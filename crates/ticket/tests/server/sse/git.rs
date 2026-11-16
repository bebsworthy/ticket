//! TCK-0134: the watcher sees pulls — a HEAD move that brings a new
//! ticket directory, and a paused HEAD switch.

use super::*;

/// A fabricated repository at the served project's root (`.git/HEAD` on
/// `ref`, the ref at `sha`) — the watcher reads HEAD from files only.
/// TCK-se8t: as git does — the ref first, then HEAD (a checkout never
/// shows HEAD on a branch whose ref is not written yet), each written
/// whole through a `.lock` sibling and renamed into place, so a tick
/// never reads a truncated ref.
fn fabricate_head(root: &Path, branch: &str, sha: &str) {
    let git = root.join(".git");
    std::fs::create_dir_all(git.join("refs/heads")).unwrap();
    write_like_git(&git.join("refs/heads").join(branch), &format!("{sha}\n"));
    write_like_git(&git.join("HEAD"), &format!("ref: refs/heads/{branch}\n"));
}

/// `path`'s new content via `<path>.lock` and a rename (atomic).
fn write_like_git(path: &Path, content: &str) {
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    std::fs::write(&lock, content).unwrap();
    std::fs::rename(&lock, path).unwrap();
}

const SHA_A: &str = "1111111111111111111111111111111111111111";

const SHA_B: &str = "2222222222222222222222222222222222222222";

/// The mirror directory of `id` under the served project's task dir.
fn ticket_dir(server: &Server, id: &str) -> PathBuf {
    std::fs::read_dir(server.root.join("docs/tasks"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{id}-"))
        })
        .expect("ticket dir")
        .path()
}

#[test]
fn a_pulled_head_move_and_new_directory_announce_a_task_event() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "Already here"], None);
    let id = r("TCK-0001");
    fabricate_head(&server.root, "main", SHA_A);
    // A mutation records the fingerprint (first sight).
    cli(&server, &["task", &id, "update"], Some(r#"{"release": 1}"#));
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    // "The pull": HEAD advances and brings a new ticket directory.
    let pulled = "TCK-p0zq";
    let source = ticket_dir(&server, &id);
    let target = server.root.join(format!("docs/tasks/{pulled}-Pulled_In"));
    std::fs::create_dir_all(&target).unwrap();
    let md = std::fs::read_to_string(source.join("ticket.md"))
        .unwrap()
        .replace(&id, pulled)
        .replace("title: Already here", "title: Pulled in");
    std::fs::write(target.join("ticket.md"), md).unwrap();
    std::fs::copy(source.join("history.log"), target.join("history.log")).unwrap();
    fabricate_head(&server.root, "main", SHA_B);

    let mut seen = Vec::new();
    let deadline = Instant::now() + EXPECT;
    while Instant::now() < deadline {
        let Some(frame) = client.next_named("task", Duration::from_millis(500)) else {
            continue;
        };
        let data = frame.data_json();
        seen.push(data.clone());
        if data["id"] == pulled {
            break;
        }
    }
    assert!(
        seen.iter()
            .any(|data| data["id"] == pulled && data["kind"] == "created"),
        "{seen:?}"
    );
    // Adopted, through the watcher alone.
    let reply = request(
        server.port,
        "GET",
        &format!("/api/projects/TCK/tasks/{pulled}"),
        &[],
        None,
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
}

#[test]
fn a_paused_head_switch_announces_a_sync_event() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(
        &server,
        &["task", "new", "Drifts on the other branch"],
        None,
    );
    let id = r("TCK-0001");
    fabricate_head(&server.root, "main", SHA_A);
    cli(&server, &["task", &id, "update"], Some(r#"{"release": 1}"#));
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    // "The checkout": another branch, whose ticket.md differs (git writes
    // mtime = now — set it well past the generation).
    let path = ticket_dir(&server, &id).join("ticket.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("release: 1", "release: 4")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(30))
        .unwrap();
    fabricate_head(&server.root, "feature", SHA_B);

    let frame = client
        .next_named("sync", EXPECT)
        .expect("a sync event for the paused switch");
    let data = frame.data_json();
    assert_eq!(data["summary"]["conflicts"], 1, "{data}");
    // Nothing was imported behind the user's back.
    let out = run_cli(&server.world, &server.root, ["--json", "task", &id], None);
    let shown: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(shown["data"]["ticket"]["release"], 1);
}
