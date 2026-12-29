use super::*;
fn temp_dir(name: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "codeswitcher-{name}-{}-{}",
        std::process::id(),
        Local::now().timestamp_nanos_opt().unwrap()
    ));
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn rejects_past_and_invalid_dates() {
    assert!(parse_time("2020-01-01 00:00").is_err());
    assert!(parse_time("2030-02-30 25:00").is_err());
    let future = (Local::now() + chrono::Duration::hours(2))
        .format("%Y-%m-%d %H:%M")
        .to_string();
    assert!(parse_time(&future).is_ok());
}

#[test]
fn each_client_resumes_a_specific_session() {
    for (agent, expected) in [
        (
            Agent::Codex,
            vec!["exec", "resume", "--skip-git-repo-check", "abc-12", "-"],
        ),
        (Agent::ClaudeCode, vec!["--print", "--resume", "abc-12"]),
        (Agent::OpenCode, vec!["run", "--session", "abc-12"]),
        (
            Agent::Agy,
            vec!["--conversation", "abc-12", "--print=hello & test"],
        ),
    ] {
        let s = Session {
            agent,
            id: if agent == Agent::Agy {
                "default:abc-12"
            } else {
                "abc-12"
            }
            .into(),
            cwd: "project".into(),
            title: String::new(),
            updated: None,
        };
        let mut cmd = Command::new("mock");
        resume(&mut cmd, &s, "hello & test").unwrap();
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), expected);
        assert_eq!(cmd.get_current_dir(), Some(Path::new("project")));
    }
}

#[test]
fn persists_claims_once_and_serializes_same_session() {
    let dir = temp_dir("jobs");
    {
        let db = Database::open_in_dir(dir.clone()).unwrap();
        for _ in 0..3 {
            db.conn.execute("INSERT INTO scheduled_jobs(agent,sid,title,cwd,due,prompt,demo) VALUES('codex','a','test','project',100,'task',?)",[quota::is_demo_mode()]).unwrap();
        }
        let other = Database::open_in_dir(dir.clone()).unwrap();
        assert_eq!(other.jobs().unwrap().len(), 3);
        assert!(!db.claim(1, 99).unwrap());
        let guard = db.job_lock(1).unwrap().unwrap();
        assert!(db.claim(1, 100).unwrap());
        assert!(!other.claim(1, 100).unwrap());
        assert!(!other.claim(2, 101).unwrap());
        other.recover_jobs().unwrap();
        assert!(!other.claim(2, 102).unwrap());
        drop(guard);
        other.recover_jobs().unwrap();
        assert!(other.claim(2, 103).unwrap());
        let third = db.jobs().unwrap().into_iter().find(|j| j.id == 3).unwrap();
        assert!(db.remove_job(&third).is_err());
        assert!(db.cancel_job(2).is_err());
        db.cancel_job(third.id).unwrap();
        assert!(other.cancel_job(third.id).is_err());
        let cancelled = other
            .jobs()
            .unwrap()
            .into_iter()
            .find(|j| j.id == third.id)
            .unwrap();
        assert_eq!(cancelled.status, "已取消");
        assert!(db.remove_job(&third).is_err());
        assert!(!other.claim(3, 104).unwrap());
        db.remove_job(&cancelled).unwrap();
        assert!(!other.claim(3, 104).unwrap());
        assert!(db.jobs().unwrap().iter().any(|j| j.status == "待核对"));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reads_claude_session_metadata() {
    let dir = temp_dir("claude");
    let file = dir.join("id-1.jsonl");
    fs::write(&file,r#"{"sessionId":"id-1","type":"user","cwd":"project","message":{"content":[{"text":"检查构建"}]}}"#).unwrap();
    let s = claude_session(&file).unwrap();
    assert_eq!(s.title, "检查构建");
    assert_eq!(s.id, "id-1");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "read-only check of installed clients and local indexes"]
fn local_session_indexes() {
    for agent in Agent::ALL {
        let sessions = sessions(agent).unwrap();
        println!(
            "{}: {} sessions, CLI available: {}",
            agent.display_name(),
            sessions.len(),
            program(agent).is_ok()
        );
    }
}
