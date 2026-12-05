//! Exercise the shipped CLI against an isolated Unix endpoint, without X11,
//! PulseAudio, D-Bus or changes to the user's session.
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Runtime(PathBuf);

impl Runtime {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("ipc-test-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn client(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_aylur-shell"))
            .env("XDG_RUNTIME_DIR", &self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn bind(&self) -> UnixListener {
        UnixListener::bind(self.0.join("aylur-shell.sock")).unwrap()
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn reply_once(listener: UnixListener, args: &[&str], reply: &str) {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "client never connected");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("accept: {e}"),
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Vec<String>>(&line).unwrap(), args);
    stream.write_all(reply.as_bytes()).unwrap();
}

#[test]
fn print_dump_and_command_errors() {
    for (args, reply, success, stdout, stderr) in [
        (
            vec!["dump", "volume"],
            "{\"level\":42}\n",
            true,
            "{\"level\":42}\n",
            "",
        ),
        (vec!["volume", "up"], "ok\n", true, "", ""),
        (
            vec!["toggle", "calendar"],
            "error: view unavailable\n",
            false,
            "",
            "aylur-shell: view unavailable\n",
        ),
        (
            vec!["volume", "up"],
            "",
            false,
            "",
            "aylur-shell: daemon closed without a reply\n",
        ),
    ] {
        let rt = Runtime::new();
        let listener = rt.bind();
        let expected = args.clone();
        let server = std::thread::spawn(move || reply_once(listener, &expected, reply));
        let out = rt.client(&args);
        server.join().unwrap();
        assert_eq!(out.status.success(), success);
        assert_eq!(String::from_utf8(out.stdout).unwrap(), stdout);
        assert_eq!(String::from_utf8(out.stderr).unwrap(), stderr);
    }
}

#[test]
fn bar_retries_past_the_normal_client_deadline() {
    let rt = Runtime::new();
    let path = rt.0.join("aylur-shell.sock");
    let server = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1250));
        reply_once(UnixListener::bind(path).unwrap(), &["bar", "left"], "ok\n");
    });
    let out = rt.client(&["bar", "left"]);
    server.join().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty());
}
