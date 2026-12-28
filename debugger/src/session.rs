use super::*;
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

enum Event {
    Request(Value),
    End,
    Hook(usize, usize, TcpStream),
    Output(&'static str, String),
}

struct Session {
    child: Child,
    _temp: tempfile::TempDir,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn capture(reader: impl io::Read + Send + 'static, category: &'static str, tx: Sender<Event>) {
    thread::spawn(move || {
        for line in io::BufReader::new(reader).lines().map_while(Result::ok) {
            if tx
                .send(Event::Output(category, format!("{line}\n")))
                .is_err()
            {
                break;
            }
        }
    });
}

fn launch(path: &std::path::Path, tx: Sender<Event>) -> Result<Session, String> {
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let exe = build_native(
        path,
        &BuildOptions {
            opt_level: OptLevel::None,
            debug_hooks: true,
            output: Some(
                temp.path()
                    .join(format!("program{}", std::env::consts::EXE_SUFFIX)),
            ),
        },
    )?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .env(
            "RLANG_DEBUG_ADDR",
            listener
                .local_addr()
                .map_err(|e| e.to_string())?
                .to_string(),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    capture(child.stdout.take().unwrap(), "stdout", tx.clone());
    capture(child.stderr.take().unwrap(), "stderr", tx.clone());
    thread::spawn(move || {
        let Ok((socket, _)) = listener.accept() else {
            return;
        };
        for msg in io::BufReader::new(&socket).lines().map_while(Result::ok) {
            let Some(data) = msg.strip_prefix("STEP ") else {
                continue;
            };
            let mut parts = data.split(':');
            if parts.next() != Some("0") {
                if (&socket).write_all(b"OK\n").is_err() {
                    break;
                }
                continue;
            }
            let line = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
            let col = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
            let Ok(reply) = socket.try_clone() else { break };
            if tx.send(Event::Hook(line, col, reply)).is_err() {
                break;
            }
        }
    });
    Ok(Session { child, _temp: temp })
}

pub fn run() {
    let (tx, rx) = mpsc::channel();
    let input = tx.clone();
    thread::spawn(move || {
        let mut reader = io::BufReader::new(io::stdin().lock());
        while let Some(request) = read_dap(&mut reader) {
            if input.send(Event::Request(request)).is_err() {
                return;
            }
        }
        let _ = input.send(Event::End);
    });
    let mut writer = io::BufWriter::new(io::stdout().lock());
    let mut seq = 1;
    let mut emit = |kind, data| send_dap(&mut writer, &mut seq, kind, data);
    let mut program = PathBuf::new();
    let mut breakpoints = HashSet::<usize>::new();
    let mut step = false;
    let mut paused: Option<(usize, usize, TcpStream)> = None;
    let mut session: Option<Session> = None;
    loop {
        let msg = match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(Event::Request(request)) => request,
            Ok(Event::Output(category, output)) => {
                emit(
                    "event",
                    json!({"event":"output","body":{"category":category,"output":output}}),
                );
                continue;
            }
            Ok(Event::Hook(line, col, mut stream)) => {
                if step || breakpoints.contains(&line) {
                    paused = Some((line, col, stream));
                    emit(
                        "event",
                        json!({"event":"stopped","body":{"reason":if step {"step"} else {"breakpoint"},"threadId":1,"allThreadsStopped":true}}),
                    );
                } else {
                    let _ = stream.write_all(b"OK\n");
                }
                continue;
            }
            Ok(Event::End) => break,
            Err(_) => {
                if let Some(status) = session
                    .as_mut()
                    .and_then(|s| s.child.try_wait().ok().flatten())
                {
                    emit(
                        "event",
                        json!({"event":"exited","body":{"exitCode":status.code().unwrap_or(1)}}),
                    );
                    emit("event", json!({"event":"terminated"}));
                    break;
                }
                continue;
            }
        };
        let cmd = msg["command"].as_str().unwrap_or("");
        let args = &msg["arguments"];
        let result: Result<Value, String> = match cmd {
            "initialize" => Ok(json!({"supportsConfigurationDoneRequest":true})),
            "launch" if args["program"].is_string() => {
                program = PathBuf::from(args["program"].as_str().unwrap());
                step = args["stopOnEntry"].as_bool().unwrap_or(false);
                Ok(json!({}))
            }
            "setBreakpoints" => {
                breakpoints.clear();
                let mut points = Vec::new();
                for bp in args["breakpoints"].as_array().into_iter().flatten() {
                    if let Some(line) = bp["line"].as_u64() {
                        breakpoints.insert(line as usize);
                        points.push(json!({"verified":true,"line":line}));
                    }
                }
                Ok(json!({"breakpoints":points}))
            }
            "configurationDone" if session.is_none() => launch(&program, tx.clone()).map(|s| {
                session = Some(s);
                json!({})
            }),
            "threads" => Ok(json!({"threads":[{"id":1,"name":"main"}]})),
            "stackTrace" if paused.is_some() => {
                let (line, col, _) = paused.as_ref().unwrap();
                Ok(
                    json!({"stackFrames":[{"id":1,"name":"current statement","line":line,"column":col,"source":{"path":program}}],"totalFrames":1}),
                )
            }
            "scopes" => Ok(json!({"scopes":[]})),
            "continue" | "stepIn" if paused.is_some() => {
                step = cmd == "stepIn";
                let (_, _, mut stream) = paused.take().unwrap();
                stream
                    .write_all(b"OK\n")
                    .map(|_| json!({"allThreadsContinued":true}))
                    .map_err(|e| e.to_string())
            }
            "disconnect" => Ok(json!({})),
            _ => Err(format!("Unsupported or invalid request: {cmd}")),
        };
        let mut response = json!({"command":cmd,"request_seq":msg["seq"],"success":result.is_ok()});
        match result {
            Ok(body) => response["body"] = body,
            Err(err) => response["message"] = json!(err),
        }
        emit("response", response);
        if cmd == "initialize" {
            emit("event", json!({"event":"initialized"}));
        }
        if cmd == "disconnect" {
            break;
        }
    }
}
