//! 執行 `codex` 與 `agy`，向帳號查詢目前的額度。兩者都只是查詢，不會呼叫模型。

use crate::connect::Place;
use quota_core::tool::{Account, ReadError, Tool};
use quota_core::{agy, codex};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 最多等這麼久。WSL 沒有啟動時，光是開機就要好幾秒。
const LIMIT: Duration = Duration::from_secs(40);

/// 讀取 Codex 或 AGY 的額度。Claude 是由 status line 主動送來的，不能查詢。
pub fn read(tool: Tool, place: &Place) -> Result<Account, ReadError> {
    match tool {
        Tool::Claude => Err(ReadError::Failed("額度由 status line 提供".into())),
        Tool::Codex => read_codex(tool_command(place, "codex", &["app-server"])?, LIMIT),
        Tool::Agy => read_agy(tool_command(place, "agy", &["usage", "--json"])?, LIMIT),
    }
}

/// 所選的位置能不能執行 Claude Code。
pub fn has_claude(place: &Place) -> bool {
    let run = |command| {
        let mut session = Session::start(command, false, LIMIT)?;
        while session.next_line()?.is_some() {}
        session.finish()
    };
    tool_command(place, "claude", &["--version"])
        .and_then(run)
        .is_ok_and(|end| end.status.is_some_and(|s| s.success()))
}

fn read_codex(command: Command, limit: Duration) -> Result<Account, ReadError> {
    let mut session = Session::start(command, true, limit)?;
    let version = env!("CARGO_PKG_VERSION");
    session.send(&json!({
        "id": 1,
        "method": "initialize",
        "params": { "clientInfo": { "name": "ai_quota_monitor", "title": null, "version": version } },
    }));
    let hello = session.response(1)?;
    if let Some(why) = hello["error"]["message"].as_str() {
        return Err(ReadError::Failed(why.into()));
    }
    session.send(&json!({ "method": "initialized" }));
    session.send(&json!({ "id": 2, "method": "account/rateLimits/read" }));
    codex::parse(&session.response(2)?, now())
}

fn read_agy(command: Command, limit: Duration) -> Result<Account, ReadError> {
    let mut session = Session::start(command, false, limit)?;
    let mut output = String::new();
    while let Some(line) = session.next_line()? {
        output.push_str(&line);
    }
    let end = session.finish()?;
    match agy::parse(&output, now()) {
        Err(ReadError::BadFormat) if !end.status.is_some_and(|s| s.success()) => {
            Err(end.error(&output))
        }
        result => result,
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

fn tool_command(place: &Place, name: &str, args: &[&str]) -> Result<Command, ReadError> {
    #[cfg(windows)]
    if *place == Place::Host {
        let program = find_program(name, program_dirs()).ok_or(ReadError::NotInstalled)?;
        let mut command = Command::new(program);
        command.args(args);
        crate::connect::hide_console(&mut command);
        return Ok(command);
    }
    // Mac 沒有內建 timeout。其他地方多一層保險：WSL 裡的程式不會跟著 wsl.exe 一起結束。
    let guard = if cfg!(target_os = "macos") {
        String::new()
    } else {
        format!("timeout -k 2 {} ", LIMIT.as_secs() - 2)
    };
    Ok(shell(
        place,
        &format!("exec {guard}{name} {}", args.join(" ")),
    ))
}

/// 用使用者的登入 shell 執行一行指令，才找得到裝在 nvm 等位置的工具。
/// `BROWSER` 讓 AGY 在需要登入時不會自己打開瀏覽器。
fn shell(place: &Place, line: &str) -> Command {
    const SCRIPT: &str =
        r#"export BROWSER=true NO_COLOR=1 TERM=dumb; exec "${SHELL:-/bin/sh}" -lic "$1""#;
    let mut command = match place {
        Place::Host => Command::new("sh"),
        Place::Wsl { distro } => {
            let mut command = crate::connect::wsl();
            command.args(["-d", distro, "--exec", "sh"]);
            command
        }
    };
    command.args(["-c", SCRIPT, "sh", line]);
    command
}

/// 可能放著命令列工具的資料夾：`PATH`，以及 npm 與官方安裝程式的預設位置。
#[cfg(windows)]
fn program_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<_> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    dirs.extend(std::env::var_os("APPDATA").map(|d| std::path::Path::new(&d).join("npm")));
    dirs.extend(std::env::home_dir().map(|d| d.join(".local").join("bin")));
    dirs
}

#[cfg(windows)]
fn find_program(
    name: &str,
    dirs: impl IntoIterator<Item = std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    dirs.into_iter()
        .flat_map(|dir| ["exe", "cmd", "bat"].map(|ext| dir.join(format!("{name}.{ext}"))))
        .find(|path| path.is_file())
}

/// 執行中的程式。離開時一定會結束它。
struct Session {
    child: Child,
    lines: Receiver<String>,
    errors: Arc<Mutex<Vec<u8>>>,
    errors_done: JoinHandle<()>,
    deadline: Instant,
}

struct End {
    status: Option<ExitStatus>,
    stderr: String,
}

impl End {
    /// 程式沒有給出可用的內容就結束了，說明原因。
    fn error(&self, stdout: &str) -> ReadError {
        match self.status.and_then(|s| s.code()) {
            Some(127) => ReadError::NotInstalled,
            Some(124) => ReadError::Timeout,
            _ if self.stderr.trim().is_empty() => ReadError::explain(stdout),
            _ => ReadError::explain(&self.stderr),
        }
    }
}

impl Session {
    /// `talk` 表示之後會用 `send` 送訊息給它。
    fn start(mut command: Command, talk: bool, limit: Duration) -> Result<Session, ReadError> {
        let deadline = Instant::now() + limit;
        let stdin = if talk { Stdio::piped() } else { Stdio::null() };
        let mut child = command
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => ReadError::NotInstalled,
                _ => ReadError::Failed(e.to_string()),
            })?;

        let (sender, lines) = mpsc::channel();
        let mut stdout = BufReader::new(child.stdout.take().expect("已指定 piped"));
        thread::spawn(move || {
            let mut line = Vec::new();
            while stdout.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line).into_owned();
                if sender.send(text).is_err() {
                    break;
                }
                line.clear();
            }
        });

        let errors = Arc::new(Mutex::new(Vec::new()));
        let mut stderr = child.stderr.take().expect("已指定 piped");
        let errors_done = thread::spawn({
            let errors = errors.clone();
            move || {
                let mut part = [0; 1024];
                while let Ok(n @ 1..) = stderr.read(&mut part) {
                    let mut all = errors.lock().unwrap_or_else(PoisonError::into_inner);
                    all.extend_from_slice(&part[..n]);
                }
            }
        });
        Ok(Session {
            child,
            lines,
            errors,
            errors_done,
            deadline,
        })
    }

    fn send(&mut self, message: &Value) {
        if let Some(pipe) = &mut self.child.stdin {
            // 對方已經結束時會寫入失敗，接著讀取就會知道原因。
            let _ = writeln!(pipe, "{message}").and_then(|()| pipe.flush());
        }
    }

    /// 下一行輸出，含換行。程式結束時是 `None`。
    fn next_line(&mut self) -> Result<Option<String>, ReadError> {
        let mut ended = false;
        loop {
            match self.lines.recv_timeout(Duration::from_millis(200)) {
                Ok(line) => return Ok(Some(line)),
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
                // 程式結束了，但它留下的背景程式可能還占著輸出，不能一直等下去。
                Err(RecvTimeoutError::Timeout) if ended => return Ok(None),
                Err(RecvTimeoutError::Timeout) => {}
            }
            ended = matches!(self.child.try_wait(), Ok(Some(_)));
            if !ended && Instant::now() >= self.deadline {
                return Err(ReadError::Timeout);
            }
        }
    }

    /// 等到編號為 `id` 的回應，略過通知與其他文字。
    fn response(&mut self, id: i64) -> Result<Value, ReadError> {
        while let Some(line) = self.next_line()? {
            match serde_json::from_str::<Value>(&line) {
                Ok(message) if message["id"] == id => return Ok(message),
                _ => {}
            }
        }
        Err(self.finish()?.error(""))
    }

    /// 等程式結束。
    fn finish(&mut self) -> Result<End, ReadError> {
        self.child.stdin = None;
        while self.child.try_wait().ok().flatten().is_none() {
            if Instant::now() >= self.deadline {
                return Err(ReadError::Timeout);
            }
            thread::sleep(Duration::from_millis(20));
        }
        for _ in 0..25 {
            if self.errors_done.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let errors = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(End {
            status: self.child.try_wait().ok().flatten(),
            stderr: String::from_utf8_lossy(&errors).into_owned(),
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // 關閉 stdin 後 Codex 會自己結束，沒有結束才強制中止。
        self.child.stdin = None;
        for _ in 0..50 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_secs(20);

    #[cfg(unix)]
    mod unix {
        use super::*;
        use quota_core::tool::Pool;
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use std::path::Path;

        const CODEX: &str = include_str!("../../core/tests/fixtures/codex-rate-limits.json");
        const AGY: &str = include_str!("../../core/tests/fixtures/agy-usage.json");

        fn script(body: &str) -> Command {
            let mut c = Command::new("sh");
            c.args(["-c", body]);
            c
        }

        /// 照 Codex 的規則回應：順序不對就直接結束。`answer` 是最後的回應。
        fn fake_codex(answer: &str) -> Command {
            let answer = answer.replace('\n', "");
            script(&format!(
                r#"echo 'Welcome!'
                read -r a; case $a in *'"method":"initialize"'*clientInfo*) ;; *) echo "bad: $a" >&2; exit 9;; esac
                echo '{{"id":1,"result":{{"userAgent":"x"}}}}'
                read -r a; case $a in *'"method":"initialized"'*) ;; *) echo "bad: $a" >&2; exit 9;; esac
                read -r a; case $a in *'"method":"account/rateLimits/read"'*) ;; *) exit 9;; esac
                echo '{{"method":"remoteControl/status/changed","params":{{}}}}'
                echo '{answer}'
                cat > /dev/null"#
            ))
        }

        #[test]
        fn codex_conversation() {
            let answer = format!(r#"{{"id":2,"result":{CODEX}}}"#);
            let account = read_codex(fake_codex(&answer), SOON).unwrap();
            assert_eq!(account.plan.as_deref(), Some("ChatGPT Plus"));
            assert_eq!(account.pools[0].0, Pool::Codex);
            let r = account.pools[0].1.five_hour.clone().unwrap();
            assert_eq!(r.used, 41.0);
            assert!((now() - r.seen_at).abs() < 30);
        }

        #[test]
        fn codex_signed_out() {
            let answer = r#"{"id":2,"error":{"code":-32600,"message":"codex account authentication required to read rate limits"}}"#;
            assert_eq!(
                read_codex(fake_codex(answer), SOON),
                Err(ReadError::SignedOut)
            );
        }

        #[test]
        fn agy_output() {
            let c = script(&format!("cat <<'END'\n{AGY}\nEND"));
            let account = read_agy(c, SOON).unwrap();
            assert_eq!(account.pools.len(), 2);
        }

        #[test]
        fn agy_signed_out() {
            let c = script(r#"echo '{"status":"ERROR","response":"Please sign in"}'; exit 1"#);
            assert_eq!(read_agy(c, SOON), Err(ReadError::SignedOut));
            let c = script("echo 'Error: not logged in. Please sign in first' >&2; exit 1");
            assert_eq!(read_agy(c, SOON), Err(ReadError::SignedOut));
        }

        #[test]
        fn exit_codes_and_messages() {
            let failed = |body: &str| read_agy(script(body), SOON).unwrap_err();
            assert_eq!(failed("exit 127"), ReadError::NotInstalled);
            assert_eq!(failed("exit 124"), ReadError::Timeout);
            assert_eq!(
                failed("echo first >&2; echo '  the reason ' >&2; echo >&2; exit 3"),
                ReadError::Failed("the reason".into())
            );
            assert_eq!(failed("exit 3"), ReadError::Failed("沒有說明原因".into()));
            // 正常結束卻沒有看得懂的內容。
            assert_eq!(failed("echo hello"), ReadError::BadFormat);
            let codex = |body: &str| read_codex(script(body), SOON).unwrap_err();
            assert_eq!(codex("exit 127"), ReadError::NotInstalled);
            assert_eq!(
                codex("echo 'unknown command' >&2; exit 2"),
                ReadError::Failed("unknown command".into())
            );
        }

        #[test]
        fn gives_up_on_time() {
            let started = Instant::now();
            let limit = Duration::from_millis(300);
            assert_eq!(
                read_codex(script("exec sleep 30"), limit),
                Err(ReadError::Timeout)
            );
            assert_eq!(
                read_agy(script("exec sleep 30"), limit),
                Err(ReadError::Timeout)
            );
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn missing_program_is_not_installed() {
            let c = Command::new("/no/such/program");
            assert_eq!(read_agy(c, SOON), Err(ReadError::NotInstalled));
        }

        fn install(dir: &Path, name: &str, body: &str) {
            let path = dir.join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// 工具常裝在只有登入 shell 才知道的資料夾（例如 nvm）。
        #[test]
        fn finds_tools_through_the_login_shell() {
            let home = tempfile::tempdir().unwrap();
            let bin = home.path().join("my tools");
            fs::create_dir(&bin).unwrap();
            install(
                &bin,
                "agy",
                &format!("[ \"$*\" = 'usage --json' ] || exit 9\ncat <<'END'\n{AGY}\nEND"),
            );
            fs::write(
                home.path().join(".profile"),
                "echo hello from profile\nPATH=\"$HOME/my tools:$PATH\"\n",
            )
            .unwrap();
            let command = |name: &str| {
                let mut c = tool_command(&Place::Host, name, &["usage", "--json"]).unwrap();
                c.env("HOME", home.path()).env("SHELL", "/bin/sh");
                c
            };
            assert_eq!(read_agy(command("agy"), SOON).unwrap().pools.len(), 2);
            assert_eq!(
                read_agy(command("no-such-tool"), SOON),
                Err(ReadError::NotInstalled)
            );
        }

        /// 用真的 Codex CLI 確認連線規則。`CODEX_BIN` 是執行檔，`CODEX_HOME` 要是空的資料夾。
        #[test]
        #[ignore = "需要另外安裝 Codex CLI"]
        fn real_codex_signed_out() {
            let mut c = Command::new(std::env::var("CODEX_BIN").unwrap());
            c.arg("app-server").env_remove("OPENAI_API_KEY");
            assert_eq!(read_codex(c, SOON), Err(ReadError::SignedOut));
        }
    }

    #[cfg(windows)]
    mod windows {
        use super::*;
        use std::fs;

        #[test]
        fn finds_programs_by_extension() {
            let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            fs::write(a.path().join("codex"), "").unwrap(); // npm 給 sh 用的檔案，Windows 不能執行
            fs::write(b.path().join("codex.cmd"), "").unwrap();
            let dirs = [a.path().to_path_buf(), b.path().to_path_buf()];
            assert_eq!(
                find_program("codex", dirs.clone()),
                Some(b.path().join("codex.cmd"))
            );
            assert_eq!(find_program("agy", dirs), None);
        }

        #[test]
        fn runs_a_batch_file() {
            let dir = tempfile::tempdir().unwrap();
            let json = include_str!("../../core/tests/fixtures/agy-usage.json");
            fs::write(dir.path().join("out.json"), json).unwrap();
            let cmd = dir.path().join("agy.cmd");
            fs::write(
                &cmd,
                "@if not \"%1 %2\"==\"usage --json\" exit /b 9\r\n@type \"%~dp0out.json\"\r\n",
            )
            .unwrap();
            let mut c = Command::new(&cmd);
            c.args(["usage", "--json"]);
            assert_eq!(read_agy(c, SOON).unwrap().pools.len(), 2);
        }

        /// 經由真的 `wsl.exe`。`WSL_DISTRO` 是發行版，`WSL_CODEX` 是在裡面啟動 Codex 的指令。
        #[test]
        #[ignore = "需要 WSL"]
        fn through_real_wsl() {
            let place = Place::Wsl {
                distro: std::env::var("WSL_DISTRO").unwrap(),
            };
            let c = tool_command(&place, "no-such-tool", &["usage"]).unwrap();
            assert_eq!(read_agy(c, LIMIT), Err(ReadError::NotInstalled));
            let line = std::env::var("WSL_CODEX").unwrap();
            assert_eq!(
                read_codex(shell(&place, &line), LIMIT),
                Err(ReadError::SignedOut)
            );
            let gone = Place::Wsl {
                distro: "no-such-distro".into(),
            };
            let c = tool_command(&gone, "agy", &["usage"]).unwrap();
            assert!(matches!(read_agy(c, LIMIT), Err(ReadError::Failed(_))));
        }
    }
}
