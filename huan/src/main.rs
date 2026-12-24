use std::io::Write as _;
use std::fs;
use std::path::PathBuf;
use anyhow::{Result, bail};
use chrono::Utc;
use clap::Parser as _;
use crate::agent::ToolState;
use crate::session::{ContentBlock, Session};

mod session;
mod sse;
mod cortex;
mod tools;
mod agent;

#[derive(clap::Parser)]
#[command(name = "huan", about = "huan agent cli")]
struct CommandParser {
    #[command(subcommand)]
    command: Command,
}
#[derive(clap::Subcommand)]
enum Command {
    #[command(about = "create new session file with basic scaffolding")]
    New {
        #[arg(help = "new session file path", value_name = "PATH")]
        file_path: Option<String>,
    },
    #[command(about = "run one turn")]
    Run {
        #[arg(help = "session file path", value_name = "PATH")]
        file_path: PathBuf,
        #[command(flatten)]
        command: RunCommand,
    },
    Man,
    #[command(about = "migrate something")]
    Migrate,
}

#[derive(clap::Args, Debug)]
struct RunCommand {
    #[arg(short, long = "message", value_name = "ID",
        help = "select a thread with message id", conflicts_with = "fork_message_id")]
    message_id: Option<usize>,
    #[arg(long = "fork", value_name = "ID", help = "fork from message id", conflicts_with = "message_id")]
    fork_message_id: Option<usize>,
    #[arg(long, help = "default to dry run, stop before any web request or tool")]
    not_dry: bool,
    #[arg(long, help = "llm conversation api base url", value_name = "URL")]
    base_url: Option<String>,
}

static DOC_TEXT_FORMAT: &str = include_str!("../docs/text-format.md");

#[tokio::main]
async fn main() -> Result<()> {
    let command = CommandParser::parse();
    match command.command {
        Command::New{ file_path } => handle_new_session_file(file_path)?,
        Command::Run{ file_path, command } => run(file_path, command).await?,
        Command::Man => println!("{}", DOC_TEXT_FORMAT),
        Command::Migrate => migrate()?,
    }
    Ok(())
}

fn migrate() -> Result<()> {
    println!("migrate");

    // let mut session_count = 0;
    // let mut message_count = 0;
    // let mut character_count = 0;
    // for entry in fs::read_dir("/data/huan-data")? {
    //     let entry = entry?;
    //     let entry_path = entry.path();
    //     let file_name = entry_path.file_stem().unwrap().to_str().unwrap();
    //     // this is enough for directory content currently
    //     if file_name.len() == 15 && file_name.as_bytes()[8] == b'-' {
    //         let original_content = fs::read_to_string(&entry_path)?;
    //         println!("{}", file_name);
    //         let (session, _request_config) = text_repr::from_str(file_name, &original_content)?;
    //         // println!("{}", session);
    //         // if let Some(request_config) = request_config {
    //         //     println!("{}", request_config);
    //         // }
    //         session_count += 1;
    //         message_count += session.messages.len();
    //         for message in &session.messages {
    //             for block in &message.content {
    //                 if let crate::session::ContentBlock::Text{ value, .. } = block {
    //                     character_count += value.len();
    //                 } else if let crate::session::ContentBlock::Thinking{ value, .. } = block {
    //                     character_count += value.len();
    //                 }
    //             }
    //         }
    //     }
    // }
    // println!("{} {} {}", session_count, message_count, character_count);

    Ok(())
}

fn handle_new_session_file(file_path: Option<String>) -> Result<()> {
    let file_path = file_path.unwrap_or_else(|| format!("{}.yml", Utc::now().format("%Y%m%d-%H%M%S")));
    println!("create {}", file_path);
    fs::write(file_path, "name: session name\n\nuser 1:\n  content: |-\n    TODO\n")?;
    Ok(())
}

async fn run(session_file_path: PathBuf, command: RunCommand) -> Result<()> {
    let session_file_path = fs::canonicalize(session_file_path)?;
    println!("input path {}", session_file_path.display());

    let session_text = fs::read_to_string(&session_file_path)?;
    let session: Session = session_text.parse()?;
    println!("read session {}", session.name);

    let base_url = command.base_url.unwrap_or("https://api.deepseek.com/anthropic".to_string());
    // although single tool step don't require an api key,
    // but nowadays this program nearly always run agentic loops, so make this always required
    let Ok(api_key) = std::env::var("HUAN_API_KEY") else { bail!("missing env var HUAN_API_KEY") };

    let mut workspace = session_file_path.parent().unwrap().to_owned();
    // push session.workspace into session file parent directory, works for both
    // explicit absolute path (project directory known but session file may move)
    // or explicit relative path (session file is part of project directory while project directory may move)
    if let Some(explicit_workspace) = &session.workspace { workspace.push(explicit_workspace); }
    let workspace = fs::canonicalize(workspace)?;
    println!("workspace {}", workspace.display());

    let messages = session.messages;
    // determine a message linked list to run
    let thread = agent::get_thread(&messages, command.message_id, command.fork_message_id)?;
    // this is currently immutable
    let request_config = agent::get_request_config(&messages, &thread)?;
    // this is currently immutable, will not add new file content block in the middle of a turn
    let inline_files = agent::prepare_attachment_blocks(&messages, &workspace, &thread)?;

    let mut ctx = agent::AgentContext {
        base_url, api_key, dry: !command.not_dry, session_text,
        workspace, messages, thread, request_config, inline_files,
    };

    /* THE LOOP */ loop {
        let current_message = ctx.current_message();

        let tool_use_blocks = if current_message.role.is_assistant() {
            current_message.content.iter()
                .filter_map(|b| match b { ContentBlock::ToolUse(r#use) => Some(r#use), _ => None }).collect()
        } else if /* is user && */ let Some(parent_id) = current_message.parent_id {
            // unwrap: validated parent id exist
            let parent_message = ctx.messages.get(parent_id).unwrap();
            parent_message.content.iter().filter_map(|b| match b {
                ContentBlock::ToolUse(r#use) if !current_message.content.iter()
                    .any(|b| matches!(b, ContentBlock::ToolResult(result) if r#use.id == result.id)) => Some(r#use),
                _ => None,
            }).collect()
        } else /* user and no parent message, that goes to think step */ {
            Vec::new()
        };

        let result_message = if tool_use_blocks.is_empty() {
            println!("run think step for message {}", current_message.id);
            cortex::run(&ctx).await?
        } else {
            println!("run tools step for message {}", current_message.id);
            tools::run(&ctx, &tool_use_blocks).await?
        };

        let Some(result_message) = result_message else {
            println!("this is dry run, use --not-dry to actually run");
            return Ok(());
        };
        println!("result message {}", result_message.id);
        let end_turn = result_message.is_complete_turn();

        // update tool state
        if result_message.role.is_user() {
            for block in &result_message.content {
                if let ContentBlock::ToolResult(result) = block {
                    for block in &result.content {
                        if let crate::session::ToolResultContentBlock::ToolReference { name } = block {
                            let Some(tool_state) = ctx.request_config.tools.iter_mut().find(|t| t.definition.name == name) else {
                                println!("you return a tool-ref block with not exist tool name? {}", name); continue;
                            };
                            match tool_state.state {
                                ToolState::NotLazy => println!("you return a tool-ref block with not lazy tool name? {}", name),
                                ToolState::LazyLoaded => println!("you return a tool-ref block with loaded tool name? {}", name),
                                ToolState::LazyNotLoaded => tool_state.state = ToolState::LazyLoaded,
                            }
                        }
                    }
                }
            }
        }
        let result_message_text = result_message.to_string()?;
        ctx.session_text.push('\n');
        ctx.session_text.push_str(&result_message_text);
        match fs::write(&session_file_path, &ctx.session_text) {
            Ok(_) => println!("append session {}", session_file_path.display()),
            // write failure should abort
            Err(e) => { println!("result message\n{}", result_message_text); bail!("failed to write file? {}", e); }
        }

        if ctx.current_message().role.is_user() && result_message.role.is_user() {
            println!("this step completes incompleted tool-result message, for now you have to manually merge them");
            break;
        } else {
            ctx.thread.push(result_message.id);
            // if you can always maintain session.messages max index == max message id, use this is enough for saving new message
            ctx.messages.push(result_message);
        }

        if end_turn { println!("end turn"); break; }
        print!("Continue? ");
        std::io::stdout().flush()?; // don't forget print without newline need flush
        let mut cli_input = String::new();
        std::io::stdin().read_line(&mut cli_input)?;
        if !matches!(cli_input.trim(), "Y" | "y") { println!("user cancel"); break; }
    }
    Ok(())
}
