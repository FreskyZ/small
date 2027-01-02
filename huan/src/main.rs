use std::io::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use anyhow::{Context, Result, bail};
use clap::Parser as _;

mod logger;
mod session;
mod sse;
mod cortex;
mod tools;
mod agent;

use logger::{Logger, LogEvent};
use agent::ToolState;
use session::{ContentBlock, Session};

#[derive(clap::Parser)]
#[command(
    name = "huan",
    version = concat!(env!("CARGO_PKG_VERSION"), " (", env!("BUILD_TIMESTAMP"), ")"),
    about = "huan agent cli",
)]
struct CommandParser {
    #[command(subcommand)]
    command: Command,
}
#[derive(clap::Subcommand)]
enum Command {
    #[command(about = "create new session")]
    New {
        #[command(flatten)]
        command: NewCommand,
    },
    #[command(about = "run one turn")]
    Run {
        #[arg(help = "session file path", value_name = "PATH")]
        file_path: PathBuf,
        #[command(flatten)]
        command: RunCommand,
    },
    #[command(about = "display text format manual")]
    Man,
    #[command(about = "migrate something")]
    Migrate,
}

#[derive(Debug, clap::Args)]
struct NewCommand {
    #[arg(short, long, help = "directory to put new session file", value_name = "DIR")]
    directory: Option<String>,
    // this is positional argument
    #[arg(help = "new session file name, default to YMD-HMS if omitted", value_name = "NAME")]
    file_name: Option<String>,
    #[arg(long, help = "start a natural language chat, default to false which start an agentic workflow")]
    chat: bool,
}

#[derive(Debug, clap::Args)]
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
        Command::New{ command } => new(command)?,
        Command::Run{ file_path, command } => run(file_path, command).await?,
        Command::Man => println!("{}", DOC_TEXT_FORMAT),
        Command::Migrate => migrate()?,
    }
    Ok(())
}

fn migrate() -> Result<()> {
    println!("migrate");
    Ok(())
}

fn new(command: NewCommand) -> Result<()> {

    let directory = match command.directory {
        Some(input) => match fs::metadata(&input) {
            Ok(metadata) if !metadata.is_dir() => {
                bail!("directory path {} is not a directory", input);
            },
            Ok(_) => match fs::canonicalize(&input) {
                Ok(path) => path,
                Err(e) => bail!("failed to resolve path {}: {}", input, e),
            },
            Err(e) => bail!("failed to stat path: {}, this command don't create directory if want that", e),
        },
        None => match fs::canonicalize(".") {
            Ok(path) => path,
            Err(e) => bail!("what does it mean by cannot resolve '.'? {}", e),
        },
    };
    let file_name = command.file_name.unwrap_or_else(
        || format!("{}.yml", jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S")),
    );
    let file_path = directory.join(file_name);

    if command.chat {
        fs::write(&file_path, "name: undefined\n\nuser 2:\n  content: |-\n")?;
        println!("create {}", file_path.display());
        return Ok(());
    }

    // will pretending deepseek harness be useful for deepseek models?
    let identity = "You are an AI agent powered by DeepSeek Harness.";
    let mut content = vec![ContentBlock::Text{ name: None, value: identity.to_string() }];
    if fs::exists("AGENTS.md")? {
        let agents_md = fs::read_to_string("AGENTS.md")?.trim().to_string();
        content.push(ContentBlock::Text{ name: None, value: agents_md });
    }
    let system_message = session::Message {
        id: session::MessageId::new(1).unwrap(),
        parent_id: None,
        system_message_ids: Vec::new(),
        role: session::Role::System,
        content,
        stop: false,
        request_config: None,
        response_metadata: None,
    }.to_string()?;

    let user_message = [
        "user 2:",
        "  content: |-",
        "  system: 1",
        "  request:",
        "    thinking: true",
        "    tools: [read, glob, grep, bash]",
        "    lazy-tools: [write, edit]",
    ].join("\n");

    let header = "name: undefined\nworkspace: I guess you need to set this\n";
    let content = format!("{}\n{}\n{}\n", header, system_message, user_message);
    fs::write(file_path, content)?;
    Ok(())
}

fn get_log_path(session_file_path: &Path) -> Result<PathBuf> {

    // windows don't have state dir, fallback to data dir (%userprofile%/appdata/roaming)
    let Some(state_directory) = dirs::state_dir().or_else(dirs::data_dir) else {
        bail!("wow you live in an OS without XDG_STATE_HOME, HOME, /etc/passwd and FOLDERID_RoamingAppData");
    };
    let run_time = jiff::Timestamp::now();
    let session_file_stem = session_file_path
        .file_stem().and_then(|v| v.to_str()).unwrap_or("undefined");
    // Timestamp::strptime on ymd-hms without z result in missing z error
    let log_file_name = if let Ok(session_file_time) = jiff::civil::DateTime::strptime(
        "%Y%m%d-%H%M%S", session_file_stem).and_then(|v| jiff::tz::TimeZone::UTC.to_timestamp(v))
    {
        let duration = (run_time - session_file_time).as_secs().abs();
        format!("logs-{}-{}.jsonl", session_file_stem, duration)
    } else {
        format!("logs-{}-{}.jsonl", session_file_stem, run_time.strftime("%Y%m%d-%H%M%S"))
    };

    let mut log_path = state_directory;
    log_path.push("huan");
    log_path.push(log_file_name);
    Ok(log_path)
}

async fn run(session_file_path: PathBuf, command: RunCommand) -> Result<()> {
    let session_file_path = fs::canonicalize(session_file_path)?;
    println!("input path {}", session_file_path.display());

    let log_path = get_log_path(&session_file_path)?;
    println!("log path {}", log_path.display());
    let logger = Logger::new(log_path)?;

    try_run(logger.clone(), session_file_path, command).await
        .inspect_err(|e| logger.log(LogEvent::CriticalError(e.to_string())))
}

async fn try_run(logger: Logger, session_file_path: PathBuf, command: RunCommand) -> Result<()> {
    logger.log(LogEvent::RunStart { session_file_path: &session_file_path, command: &command });

    let session_text = fs::read_to_string(&session_file_path)?;
    let session: Session = session_text.parse()?;
    logger.log(LogEvent::SessionLoaded {
        name: &session.name,
        workspace: session.workspace.as_deref(),
        message_count: session.messages.iter().count(),
    });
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
    let workspace = fs::canonicalize(&workspace).with_context(|| format!("failed to resolve {}", workspace.display()))?;
    logger.log(LogEvent::WorkspaceResolved(&workspace));
    println!("workspace {}", workspace.display());

    let messages = session.messages;
    // determine a message linked list to run
    let thread = agent::get_thread(&messages, command.message_id, command.fork_message_id)?;
    logger.log(LogEvent::ThreadResolved(&thread));
    // this is currently immutable
    let request_config = agent::get_request_config(&messages, &thread)?;
    logger.log(LogEvent::RequestConfigResolved(&request_config));
    // this is currently immutable, will not add new file content block in the middle of a turn
    let inline_files = agent::prepare_attachment_blocks(&logger, &messages, &workspace, &thread)?;

    let mut ctx = agent::AgentContext {
        logger,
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
            ctx.logger.log(LogEvent::RunEnd{ kind: "dry-run".to_string() });
            break;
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
                                ctx.logger.log(LogEvent::Other(
                                    format!("you return a tool-ref block with not exist tool name? {}", name)));
                                continue;
                            };
                            match tool_state.state {
                                ToolState::NotLazy => ctx.logger.log(
                                    LogEvent::Other(format!("you return a tool-ref block with not lazy tool name? {}", name))),
                                ToolState::LazyLoaded => ctx.logger.log(
                                    LogEvent::Other(format!("you return a tool-ref block with loaded tool name? {}", name))),
                                ToolState::LazyNotLoaded => tool_state.state = ToolState::LazyLoaded,
                            }
                        }
                    }
                }
            }
        }
        ctx.logger.log(LogEvent::ToolStateUpdated(&ctx.request_config.tools));
        let result_message_text = result_message.to_string()?;
        ctx.logger.log(LogEvent::NewMessage(&result_message_text));

        ctx.session_text.push('\n');
        ctx.session_text.push_str(&result_message_text);
        match fs::write(&session_file_path, &ctx.session_text) {
            Ok(_) => println!("append session {}", session_file_path.display()),
            // write failure should abort
            Err(e) => { println!("result message\n{}", result_message_text); bail!("failed to write file? {}", e); }
        }
        ctx.logger.log(LogEvent::SessionCommitted { session_file_path: &session_file_path, message_id: result_message.id });

        if ctx.current_message().role.is_user() && result_message.role.is_user() {
            println!("this step completes incompleted tool-result message, for now you have to manually merge them");
            ctx.logger.log(LogEvent::RunEnd{ kind: "incomplete-tool-result-message-completion".to_string() });
            break;
        } else {
            ctx.thread.push(result_message.id);
            // if you can always maintain session.messages max index == max message id, use this is enough for saving new message
            ctx.messages.push(result_message);
        }

        if end_turn {
            println!("end turn");
            ctx.logger.log(LogEvent::RunEnd{ kind: "end-turn".to_string() });
            break;
        }
        print!("Continue? ");
        std::io::stdout().flush()?; // don't forget print without newline need flush
        let mut cli_input = String::new();
        std::io::stdin().read_line(&mut cli_input)?;
        if !matches!(cli_input.trim(), "Y" | "y") {
            println!("user cancel");
            ctx.logger.log(LogEvent::RunEnd{ kind: "user-cancel".to_string() });
            break;
        }
    }
    Ok(())
}
