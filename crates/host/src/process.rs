//! 執行一個指令並收下全部輸出，但不會無限等待。

use std::io::{self, Read, Write};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// 和 `Command::output` 相同，但可以給 stdin 內容，而且超過 `limit` 就中止並回報 `TimedOut`。
pub fn output(command: &mut Command, input: &str, limit: Duration) -> io::Result<Output> {
    let deadline = Instant::now() + limit;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // 三個管線同時處理，資料再多也不會互相等待。
    let mut stdin = child.stdin.take().expect("已指定 piped");
    let input = input.to_owned();
    thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes()); // 對方提早結束時，由結束代碼回報
    });
    let stdout = collect(child.stdout.take().expect("已指定 piped"));
    let stderr = collect(child.stderr.take().expect("已指定 piped"));
    while !(stdout.is_finished() && stderr.is_finished() && child.try_wait()?.is_some()) {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, "太久沒有回應"));
        }
        thread::sleep(Duration::from_millis(10));
    }
    let finished = |reader: thread::JoinHandle<io::Result<Vec<u8>>>| {
        reader
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("讀取輸出時異常中止")))
    };
    Ok(Output {
        status: child.wait()?,
        stdout: finished(stdout)?,
        stderr: finished(stderr)?,
    })
}

fn collect(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut all = Vec::new();
        pipe.read_to_end(&mut all).map(|_| all)
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(body: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", body]);
        c
    }

    #[test]
    fn passes_input_and_collects_everything() {
        // 比管線的緩衝區還大，兩邊同時讀寫也不能卡住。
        let big = "字".repeat(200_000);
        let out = output(
            &mut sh("cat; echo oops >&2; exit 3"),
            &big,
            Duration::from_secs(20),
        )
        .unwrap();
        assert_eq!(out.status.code(), Some(3));
        assert_eq!(out.stdout, big.as_bytes());
        assert_eq!(out.stderr, b"oops\n");
    }

    #[test]
    fn gives_up_on_time() {
        let started = Instant::now();
        let error = output(&mut sh("exec sleep 30"), "", Duration::from_millis(300)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
