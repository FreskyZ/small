use std::fmt::Write as _;
use std::process::Stdio;
use std::time::Duration;
use anyhow::{bail, Context as _, Result};
use serde::Deserialize;
use tokio::io::AsyncReadExt as _;

use super::MAX_CONTENT_BYTES;
use super::schema::{ToolDefinition, JsonSchema};
use super::schema::{ToolRunContext, ToolResult, Tool};

// the shell tool
// // why do many agents call this terminal tool? an cli application is not a pseudo terminal

// compare to assistant message's must be byte level same as original value, this can modify directly,
// include trim, trim inside lines and replace \t
macro_rules! normalize_text { ($value:expr) => {
    // str::replace always create new string, so should be after split.map.join instead of inside map
    $value.trim_ascii().lines().map(|v| v.trim_ascii_end()).collect::<Vec<_>>().join("\n").replace('\t', "  ")
} }

const DEFAULT_TIMEOUT: u64 = 120;
// after killing, how long to wait for pipes to close and the child to be reaped
const KILL_GRACE_TIMEOUT: u64 = 2;

#[derive(Deserialize)]
pub struct RunShellInput {
    pub command: String,
    // default to DEFAULT_TIMEOUT_SECS
    #[serde(alias = "timeout_secs", alias = "timeout-secs", alias = "timeoutSecs")]
    pub timeout: Option<u64>,
    // this is already saved in persistant storage, not real dead code
    #[allow(dead_code)]
    pub description: String,
}

// Kill the whole process group of the shell child when dropped, so both timeout
// and external cancellation (dropping the Tool::run future) clean up grandchildren
// that Child's kill_on_drop alone would leave running.
struct KillGuard {
    #[cfg(unix)]
    pgid: Option<libc::pid_t>,
}
impl KillGuard {
    fn new(child: &tokio::process::Child) -> Self {
        #[cfg(not(unix))]
        let _ = child;
        Self {
            // child was spawned with process_group(0), so its pid is the new group id
            #[cfg(unix)]
            pgid: child.id().map(|pid| pid as libc::pid_t),
        }
    }
    fn kill_group(&self) {
        #[cfg(unix)]
        if let Some(pgid) = self.pgid {
            // negative pid targets the whole process group
            unsafe { libc::kill(-pgid, libc::SIGKILL); }
        }
    }
    fn disarm(&mut self) {
        #[cfg(unix)]
        { self.pgid = None; }
    }
}
impl Drop for KillGuard {
    fn drop(&mut self) { self.kill_group(); }
}

// Bounded capture: keep draining the pipe until eof so the child never blocks on
// a full pipe, but only retain the first MAX_CONTENT_BYTES bytes.
struct CappedOutput {
    bytes: Vec<u8>,
    truncated: bool,
}
impl CappedOutput {
    fn new() -> Self { Self { bytes: Vec::new(), truncated: false } }
    fn push(&mut self, chunk: &[u8]) {
        let keep = chunk.len().min(MAX_CONTENT_BYTES.saturating_sub(self.bytes.len()));
        self.bytes.extend_from_slice(&chunk[..keep]);
        if keep < chunk.len() { self.truncated = true; }
    }
}
async fn pump_pipe<R: tokio::io::AsyncRead + Unpin>(reader: &mut R, output: &mut CappedOutput) -> std::io::Result<()> {
    let mut buffer = [0u8; 8192];
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 { break; }
        output.push(&buffer[..read]);
    }
    Ok(())
}

fn clamp_text(text: &mut String, truncated: &mut bool) {
    if text.len() > MAX_CONTENT_BYTES {
        text.truncate(text.floor_char_boundary(MAX_CONTENT_BYTES));
        *truncated = true;
    }
}

pub struct RunShellTool;
impl Tool for RunShellTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "bash",
        description: "Run bash command synchronously. A timeout kills the whole process group.",
        input_schema: JsonSchema::object(&[
            ("command", JsonSchema::string("The command to run.")),
            ("timeout", JsonSchema::ranged_number(
                "Timeout in seconds after which the command and its process group are killed. Defaults to 120 seconds.",
                std::range::RangeInclusive { start: 1, last: 86400 })),
            ("description", JsonSchema::string("Provide a description to use when the agent prompt user for approval or later to diagnostic unexpected errors.")),
        ], &["command", "description"]),
        readonly: false,
    };
    type Input = RunShellInput;
    async fn run(ctx: ToolRunContext<'_>, input: RunShellInput) -> Result<ToolResult> {

        if ctx.dry {
            return Ok(ctx.make_text_result(format!("dry run command {} cwd {}", input.command, ctx.workspace.display())));
        }
        let timeout = input.timeout.unwrap_or(DEFAULT_TIMEOUT);
        if timeout == 0 {
            bail!("timeout must be greater than 0");
        }

        let mut command = tokio::process::Command::new("bash");
        command.args(["-c", &input.command]);
        command.env_clear(); // is env clear ok for start a shell? yes
        command.env("BASH_ENV", "/etc/non-interactive-env");
        command.current_dir(ctx.workspace);
        // match Command::output() default behavior, do not let the command wait on our stdin
        command.stdin(Stdio::null());
        command.stdout(Stdio::piped());
        command.stderr(Stdio::piped());
        command.kill_on_drop(true);
        // own process group, so timeout and cancellation can kill grandchildren too
        #[cfg(unix)]
        command.process_group(0);

        let mut child = command.spawn()?;
        let mut kill_guard = KillGuard::new(&child);
        let mut stdout_pipe = child.stdout.take().expect("stdout is piped");
        let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
        let mut stdout_output = CappedOutput::new();
        let mut stderr_output = CappedOutput::new();

        let joined = tokio::time::timeout(Duration::from_secs(timeout), async {
            tokio::join!(
                pump_pipe(&mut stdout_pipe, &mut stdout_output),
                pump_pipe(&mut stderr_pipe, &mut stderr_output),
                child.wait(),
            )
        }).await;

        let exit_status = match joined {
            Ok((stdout_result, stderr_result, wait_result)) => {
                stdout_result.context("failed to read command stdout")?;
                stderr_result.context("failed to read command stderr")?;
                let status = wait_result.context("failed to wait for command")?;
                kill_guard.disarm();
                Some(status)
            }
            Err(_) => {
                kill_guard.kill_group();
                let _ = child.start_kill();
                // give the killed group a moment to close the pipes and be reaped,
                // keeping whatever partial output was captured so far
                let grace = tokio::time::timeout(Duration::from_secs(KILL_GRACE_TIMEOUT), async {
                    tokio::join!(
                        pump_pipe(&mut stdout_pipe, &mut stdout_output),
                        pump_pipe(&mut stderr_pipe, &mut stderr_output),
                        child.wait(),
                    )
                }).await;
                if matches!(grace, Ok((_, _, Ok(_)))) {
                    kill_guard.disarm();
                }
                None
            }
        };

        let mut stdout = normalize_text!(String::from_utf8_lossy_owned(std::mem::take(&mut stdout_output.bytes)));
        let mut stderr = normalize_text!(String::from_utf8_lossy_owned(std::mem::take(&mut stderr_output.bytes)));
        // normalization can expand tabs, so clamp the final text too
        let mut truncated = stdout_output.truncated || stderr_output.truncated;
        clamp_text(&mut stdout, &mut truncated);
        clamp_text(&mut stderr, &mut truncated);

        let mut result = String::new();
        result.push_str("---\n");
        match exit_status {
            Some(status) => write!(&mut result, "Run command completed with {}", status)?,
            None => write!(&mut result, "Run command timed out after {}s, killed process group", timeout)?,
        }
        write!(&mut result, ", stdout {} bytes of content", stdout.len())?;
        if !stderr.is_empty() {
            write!(&mut result, ", stderr {} bytes of content", stderr.len())?;
        }
        if truncated {
            write!(&mut result, ", output truncated at {} bytes of content", MAX_CONTENT_BYTES)?;
        }
        result.push_str("\n---\n");
        result.push_str(&stdout);
        if !stderr.is_empty() {
            result.push_str("\n------\nSTDERR\n------\n");
            result.push_str(&stderr);
        }
        // trim inplace
        result.truncate(result.trim_ascii_end().len());
        Ok(ctx.make_text_result(result))
    }
}
