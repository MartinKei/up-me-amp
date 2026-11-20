mod common;

use common::{Fake, db_dump, item};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use uma_core::{db, sync::sync};

const T1: &str = "2026-01-01T00:00:00.000Z";
const T2: &str = "2026-01-02T00:00:00.000Z";

fn setup() -> (Fake, TempDir, std::path::PathBuf) {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("t.db");
    (Fake::new(2), tmp, path)
}

#[test]
fn pagination_reads_all_pages_and_dedupes() {
    let (fake, _tmp, path) = setup();
    // 5 items with page size 2: pages of 2, 2, 1. Item "b" repeats on page 2.
    let all = vec![
        item("T-a", T1, None),
        item("T-b", T1, None),
        item("T-b", T1, None),
        item("T-c", T1, None),
        item("T-d", T1, None),
    ];
    // 4 active items with page size 2: pages of 2, 2, and a final empty page.
    let active = vec![
        item("T-a", T1, None),
        item("T-b", T1, None),
        item("T-c", T1, None),
        item("T-d", T1, None),
    ];
    fake.set_lists(&all, &active);
    for id in ["T-a", "T-b", "T-c", "T-d"] {
        fake.set_export(id, "idle", false, None);
    }
    let mut conn = db::open_writable(&path).unwrap();
    let r = sync(&mut conn, &fake.amp()).unwrap();
    assert_eq!(r.total, 4);
    let lists: Vec<_> = fake
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("threads_list"))
        .collect();
    assert_eq!(lists.len(), 6, "{lists:?}");
    assert!(
        lists
            .iter()
            .any(|c| c.contains("--offset_4_--include-archived"))
    );
    assert!(lists.iter().any(|c| c.ends_with("--offset_4_")));
}

#[test]
fn repeated_full_page_is_an_error_without_writes() {
    let (fake, _tmp, path) = setup();
    let page = [item("T-a", T1, None), item("T-b", T1, None)];
    // Offsets 0 and 2 both return the same full page.
    fake.set_lists(
        &[
            page[0].clone(),
            page[1].clone(),
            page[0].clone(),
            page[1].clone(),
            page[0].clone(),
        ],
        &[],
    );
    fake.set_export("T-a", "idle", false, None);
    fake.set_export("T-b", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    let err = sync(&mut conn, &fake.amp()).unwrap_err().to_string();
    assert!(err.contains("repeated full page"), "{err}");
    assert_eq!(db_dump(&path), (vec![], 0));
}

#[test]
fn active_not_in_inclusive_list_is_rejected_without_writes() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(
        &[item("T-a", T1, None)],
        &[item("T-a", T1, None), item("T-x", T1, None)],
    );
    fake.set_export("T-a", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    let err = sync(&mut conn, &fake.amp()).unwrap_err().to_string();
    assert!(err.contains("T-x"), "{err}");
    assert_eq!(db_dump(&path), (vec![], 0));
}

#[test]
fn first_snapshot_has_no_events_and_repeat_adds_none() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(
        &[item("T-a", T1, None), item("T-z", T1, None)],
        &[item("T-a", T1, None)],
    );
    fake.set_export("T-a", "idle", false, None);
    fake.set_export("T-z", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    let r1 = sync(&mut conn, &fake.amp()).unwrap();
    assert_eq!((r1.total, r1.exported, r1.events), (2, 2, 0));
    fake.clear_calls();
    let r2 = sync(&mut conn, &fake.amp()).unwrap();
    // Active T-a is exported again; archived T-z with the same `updated` is not.
    assert_eq!((r2.exported, r2.events), (1, 0));
    assert_eq!(fake.exports(), vec!["T-a"]);
    assert_eq!(db_dump(&path).1, 0);
}

#[test]
fn state_and_archive_changes_with_constant_updated_create_events() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(&[item("T-a", T1, None)], &[item("T-a", T1, None)]);
    fake.set_export("T-a", "running_tools", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    sync(&mut conn, &fake.amp()).unwrap();

    // Same `updated`, new agent state and input flag.
    fake.set_export("T-a", "idle", true, None);
    let r = sync(&mut conn, &fake.amp()).unwrap();
    assert_eq!(r.events, 2);

    // Same `updated`, the thread is archived now: one export for the transition.
    fake.set_lists(&[item("T-a", T1, None)], &[]);
    fake.clear_calls();
    let r = sync(&mut conn, &fake.amp()).unwrap();
    assert_eq!((r.exported, r.events), (1, 1));
    // Archived and unchanged: no export, no event.
    fake.clear_calls();
    let r = sync(&mut conn, &fake.amp()).unwrap();
    assert_eq!((r.exported, r.events), (0, 0));
    // Archived with a changed `updated`: export again.
    fake.set_lists(&[item("T-a", T2, None)], &[]);
    let r = sync(&mut conn, &fake.amp()).unwrap();
    assert_eq!(r.exported, 1);

    let c = rusqlite::Connection::open(&path).unwrap();
    let ev: Vec<String> = c
        .prepare("SELECT field||':'||ifnull(old,'')||'->'||ifnull(new,'') FROM events ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        ev,
        vec![
            "agent_state:running_tools->idle",
            "waiting_on_input:false->true",
            "archived:false->true"
        ]
    );
}

#[test]
fn missing_rows_are_kept() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(
        &[item("T-a", T1, None), item("T-b", T1, None)],
        &[item("T-a", T1, None), item("T-b", T1, None)],
    );
    fake.set_export("T-a", "idle", false, None);
    fake.set_export("T-b", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    sync(&mut conn, &fake.amp()).unwrap();
    fake.set_lists(&[item("T-a", T1, None)], &[item("T-a", T1, None)]);
    sync(&mut conn, &fake.amp()).unwrap();
    let rows = db_dump(&path).0;
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&format!("T-b|0|idle|0|{T1}")), "{rows:?}");
}

#[test]
fn failed_export_rolls_back_the_whole_pass() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(
        &[item("T-a", T1, None), item("T-b", T1, None)],
        &[item("T-a", T1, None), item("T-b", T1, None)],
    );
    fake.set_export("T-a", "idle", false, None);
    fake.set_export("T-b", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    sync(&mut conn, &fake.amp()).unwrap();
    let before = db_dump(&path);

    fake.set_lists(
        &[item("T-a", T2, None), item("T-b", T2, None)],
        &[item("T-a", T2, None), item("T-b", T2, None)],
    );
    fake.set_export("T-a", "working", false, None);
    fake.fail(&["threads", "export", "T-b"], 1);
    assert!(sync(&mut conn, &fake.amp()).is_err());
    assert_eq!(db_dump(&path), before);
}

#[test]
fn failed_list_rolls_back_the_whole_pass() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(&[item("T-a", T1, None)], &[item("T-a", T1, None)]);
    fake.set_export("T-a", "idle", false, None);
    let args = fake.list_args(0, false);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    fake.fail(&args, 1);
    let mut conn = db::open_writable(&path).unwrap();
    assert!(sync(&mut conn, &fake.amp()).is_err());
    assert_eq!(db_dump(&path), (vec![], 0));
}

#[test]
fn invalid_json_is_an_error() {
    let (fake, _tmp, path) = setup();
    let args = fake.list_args(0, true);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    fake.set_raw(&args, "not json");
    let mut conn = db::open_writable(&path).unwrap();
    let err = format!("{:#}", sync(&mut conn, &fake.amp()).unwrap_err());
    assert!(err.contains("invalid JSON"), "{err}");
}

#[test]
fn slow_amp_command_times_out_and_is_killed() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(&[item("T-a", T1, None)], &[item("T-a", T1, None)]);
    fake.set_export("T-a", "idle", false, None);
    fake.sleep(&["threads", "export", "T-a"], 30);
    let mut amp = fake.amp();
    amp.timeout = Duration::from_millis(300);
    let mut conn = db::open_writable(&path).unwrap();
    let start = Instant::now();
    let err = sync(&mut conn, &amp).unwrap_err().to_string();
    assert!(err.contains("timed out"), "{err}");
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(db_dump(&path), (vec![], 0));
}

#[test]
fn parent_and_cwd_are_stored() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(
        &[
            item("T-a", T1, Some("file:///work/my%20repo")),
            item("T-b", T1, Some("https://example.com/x")),
        ],
        &[item("T-a", T1, None), item("T-b", T1, None)],
    );
    fake.set_export("T-a", "idle", false, Some("T-parent"));
    fake.set_export("T-b", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    sync(&mut conn, &fake.amp()).unwrap();
    let a = db::get(&conn, "T-a").unwrap().unwrap();
    assert_eq!(a.cwd.as_deref(), Some("/work/my repo"));
    assert_eq!(a.parent_id.as_deref(), Some("T-parent"));
    let b = db::get(&conn, "T-b").unwrap().unwrap();
    assert_eq!(b.cwd, None);
    assert_eq!(b.parent_id, None);
}

#[test]
fn exited_leader_with_pipe_holder_times_out_and_group_is_killed() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(&[item("T-a", T1, None)], &[item("T-a", T1, None)]);
    fake.set_export("T-a", "idle", false, None);
    // The script prints a valid export and exits 0, but a same-group `sleep 30` keeps stdout open.
    fake.background_holder(&["threads", "export", "T-a"], 30);
    let mut amp = fake.amp();
    amp.timeout = Duration::from_millis(500);
    let mut conn = db::open_writable(&path).unwrap();
    let start = Instant::now();
    let err = sync(&mut conn, &amp).unwrap_err().to_string();
    assert!(err.contains("timed out"), "{err}");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(db_dump(&path), (vec![], 0));

    let pid = fake.bg_pid().expect("background pid");
    let deadline = Instant::now() + Duration::from_secs(3);
    let alive = |pid: i32| {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    while alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive(pid), "background holder {pid} survived");
}

#[test]
fn wrong_shaped_export_rolls_back_the_whole_pass() {
    let (fake, _tmp, path) = setup();
    fake.set_lists(
        &[item("T-a", T1, None), item("T-b", T1, None)],
        &[item("T-a", T1, None), item("T-b", T1, None)],
    );
    fake.set_export("T-a", "running_tools", true, None);
    fake.set_export("T-b", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    sync(&mut conn, &fake.amp()).unwrap();
    let before = db_dump(&path);

    // Valid JSON, wrong types: without the check this would look like a change to null and false.
    fake.set_export("T-b", "working", false, None);
    fake.set_raw(
        &["threads", "export", "T-a"],
        r#"{"meta":{"lastKnownAgentState":["idle"],"statusMessage":{"waitingOnInput":"no"}}}"#,
    );
    let err = format!("{:#}", sync(&mut conn, &fake.amp()).unwrap_err());
    assert!(err.contains("T-a"), "{err}");
    assert_eq!(db_dump(&path), before);

    fake.set_raw(&["threads", "export", "T-a"], "[]");
    assert!(sync(&mut conn, &fake.amp()).is_err());
    assert_eq!(db_dump(&path), before);
}

#[test]
fn a_null_or_missing_title_syncs_and_a_wrong_title_type_is_rejected() {
    // Amp lists a fresh thread with "title": null until it generates a title.
    let (fake, _tmp, path) = setup();
    let null_title = serde_json::json!({ "id": "T-n", "title": null, "updated": T1, "tree": null, "messageCount": 1 });
    let no_title =
        serde_json::json!({ "id": "T-m", "updated": T1, "tree": null, "messageCount": 1 });
    fake.set_lists(
        &[null_title.clone(), no_title.clone()],
        &[null_title, no_title],
    );
    fake.set_export("T-n", "idle", false, None);
    fake.set_export("T-m", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    sync(&mut conn, &fake.amp()).expect("a null or missing title must not fail the pass");
    assert_eq!(db::get(&conn, "T-n").unwrap().unwrap().title, "");
    assert_eq!(db::get(&conn, "T-m").unwrap().unwrap().title, "");

    // A malformed type stays an error, and the pass writes nothing.
    let (fake, _tmp, path) = setup();
    let bad = serde_json::json!({ "id": "T-b", "title": 42, "updated": T1, "tree": null, "messageCount": 1 });
    let bad = [bad];
    fake.set_lists(&bad, &bad);
    fake.set_export("T-b", "idle", false, None);
    let mut conn = db::open_writable(&path).unwrap();
    let err = format!("{:#}", sync(&mut conn, &fake.amp()).unwrap_err());
    assert!(err.contains("invalid type"), "{err}");
    assert_eq!(db_dump(&path), (vec![], 0));
}
