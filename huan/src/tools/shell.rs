use std::fmt::Write as _;
use anyhow::Result;
use serde::Deserialize;

use super::schema::{ToolDefinition, JsonSchema};
use super::schema::{ToolRunContext, ToolRunResult, Tool};

// the shell tool
// // why do many agents call this terminal tool? an cli application is not a pseudo terminal

// compare to assistant message's must be byte level same as original value, this can modify directly,
// include trim, trim inside lines and replace \t
// TODO check whether ai is ok to see git result without \t
macro_rules! normalize_text { ($value:expr) => {
    // str::replace always create new string, so should be after split.map.join instead of inside map
    $value.trim_ascii().lines().map(|v| v.trim_ascii_end()).collect::<Vec<_>>().join("\n").replace('\t', "  ")
} }

#[derive(Deserialize)]
pub struct RunShellInput {
    pub command: String,
    #[allow(dead_code)] // this is already saved in assistant message, not real dead code
    pub description: String,
}
pub struct RunShellTool;
impl Tool for RunShellTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "shell",
        description: "Run shell command synchronously.",
        input_schema: JsonSchema::object(&[
            ("command", JsonSchema::string("The command to run.")),
            ("description", JsonSchema::string("Provide a description to use when the agent prompt user for approval or later to diagnostic unexpected errors.")),
        ], &["command", "description"]),
    };
    type Input = RunShellInput;
    // TODO change process operations to async and add timeout
    async fn run(ctx: ToolRunContext<'_>, input: RunShellInput) -> Result<Option<ToolRunResult>> {
        // agent shell can be as complex as 100 crates or 100 programs,
        // and is very different between linux and windows, but the simplest version is like this

        if ctx.dry {
            println!("run command {} cwd {}", input.command, ctx.workspace.display());
            return Ok(None);
        }
        let mut command = std::process::Command::new("zsh");
        command.args(["-c", &input.command]);
        command.env_clear(); // is env clear ok for start a shell?
        command.current_dir(&ctx.workspace);
        let output = command.output()?;

        let stdout = normalize_text!(String::from_utf8_lossy_owned(output.stdout));
        let stderr = normalize_text!(String::from_utf8_lossy_owned(output.stderr));

        let mut result = String::new();
        result.push_str("---\n");
        write!(&mut result, "Run command completed with {}", output.status)?;
        write!(&mut result, ", stdout {} bytes of content", stdout.len())?;
        if !stderr.is_empty() {
            write!(&mut result, ", stderr {} bytes of content", stderr.len())?;
        }
        result.push_str("\n---\n");
        result.push_str(&stdout);
        if !stderr.is_empty() {
            result.push_str("\n------\nSTDERR\n------\n");
            result.push_str(&stderr);
        }
        // trim inplace
        result.truncate(result.trim_ascii_end().len());
        Ok(Some(ToolRunResult::text(result)))
    }
}
