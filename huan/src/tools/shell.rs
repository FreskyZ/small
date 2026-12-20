use std::fmt::Write as _;
use anyhow::Result;
use serde::Deserialize;

use super::schema::{ToolDefinition, JsonSchema};
use super::schema::{ToolRunContext, ToolRunResult, Tool};

// the shell tool
// // why do many agents call this terminal tool? an cli application is not a pseudo terminal

#[derive(Deserialize)]
pub struct RunShellInput {
    pub command: String,
    #[allow(dead_code)] // this is already saved in assistant message, not real dead code
    pub description: String,
}
pub struct RunShellTool;
impl Tool for RunShellTool {

    const NAME: &str = "shell";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Run shell command synchronously.",
        input_schema: JsonSchema::object(&[
            ("command", JsonSchema::string("The command to run.")),
            ("description", JsonSchema::string("Provide a description to use when the agent prompt user for approval or later to diagnostic unexpected errors.")),
        ], &["command", "description"]),
    };

    type Input = RunShellInput;
    // TODO change process operations to async and add timeout
    async fn handle(ctx: ToolRunContext<'_>, input: RunShellInput) -> Result<ToolRunResult> {
        // agent shell can be as complex as 100 crates or 100 programs,
        // and is very different between linux and windows, but the simplest version is like this

        if ctx.dry {
            println!("run command {} cwd {}", input.command, ctx.workspace.display());
            return Ok(ToolRunResult::dry());
        }
        let mut command = std::process::Command::new("zsh");
        command.args(["-c", &input.command]);
        command.env_clear(); // is env clear ok for start a shell?
        command.current_dir(&ctx.workspace);
        let output = command.output()?;

        let mut result = String::new();
        result.push_str("---\n");
        write!(&mut result, "Run command completed with {}", output.status)?;
        write!(&mut result, ", stdout {} bytes of content", output.stdout.len())?;
        if !output.stderr.is_empty() {
            write!(&mut result, ", stderr {} bytes of content", output.stderr.len())?;
        }
        result.push_str("\n---\n");
        result.push_str(&String::from_utf8_lossy_owned(output.stdout));
        if !output.stderr.is_empty() {
            result.push_str("------\nSTDERR\n------\n");
            result.push_str(&String::from_utf8_lossy_owned(output.stderr));
        }
        // trim inplace
        result.truncate(result.trim_ascii_end().len());
        Ok(ToolRunResult::from_value(result))
    }
}
