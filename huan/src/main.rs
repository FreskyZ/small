use std::{io::Write as _, path::Path};
use std::fs;
use std::path::PathBuf;
use anyhow::{Context as _, Result, bail};
use chrono::Utc;
use clap::Parser as _;

use crate::session::{ContentBlock, FileContentBlock, Message, Session};

mod session;
mod text_repr;
mod sse;
mod tools;
mod llm;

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
    // cannot use FileService(FileServiceCommand) for nested subcommand?
    #[command(name = "files-api", about = "work with llm provider's files api")]
    FileService{
        #[command(subcommand)]
        command: FileServiceCommand,
    },
    #[command(about = "search the web for structured result")]
    WebSearch {
        #[command(flatten)]
        command: WebSearchCommand,
    },
    #[command(about = "search the web for structured result")]
    WebFetch {
        #[arg(help = "url")]
        url: String,
    },
    #[command(about = "migrate something")]
    Migrate,
}

#[derive(clap::Args, Debug)]
struct RunCommand {
    #[arg(short, long, help = "select a thread with message id", value_name = "ID")]
    message_id: Option<usize>,
    #[arg(long, help = "fork from exact message id", requires = "message_id")]
    fork: bool,
    #[arg(long, help = "default to dry run, stop before any web request or tool")]
    not_dry: bool,
    #[arg(long, help = "llm conversation api base url", value_name = "URL")]
    base_url: Option<String>,
}
#[derive(clap::Subcommand, Debug)]
enum FileServiceCommand {
    #[command(about = "upload file")]
    Upload {
        #[arg(help = "file path or url")]
        uri: String,
        #[arg(short, long, help = "upload purpose")]
        purpose: String,
        // TODO can this be chrono datatime
        #[arg(short, long, help = "expire time")]
        expires: Option<String>,
        // TODO can this be reqwest url
        #[arg(long, help = "file service base url")]
        base_url: Option<String>,
    },
    #[command(about = "list files")]
    List {
        #[arg(long, help = "file service base url")]
        base_url: Option<String>,
    },
    #[command(about = "list files")]
    Remove {
        #[arg(long, help = "file-id to remove")]
        id: String,
        #[arg(long, help = "file service base url")]
        base_url: Option<String>,
    },
}
#[derive(clap::Args, Debug)]
struct WebSearchCommand {
    #[arg(short, long, help = "search query, can use site:, double quoted, negative, before:, after: syntax")]
    query: String,
    #[arg(short = 'n', long, help = "result count")]
    count: Option<usize>,
    #[arg(short, long, help = "original question to help improve search result")]
    original_question: Option<String>,
    #[arg(short = 'c', long, help = "include content")]
    include_content: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let command = CommandParser::parse();
    match command.command {
        Command::New{ file_path } => handle_new_session_file(file_path)?,
        Command::Run{ file_path, command } => run(file_path, command).await?,
        Command::FileService{ command } => handle_file_service_command(command),
        Command::WebSearch { command } => handle_web_search_command(command),
        Command::WebFetch { url } => handle_web_fetch_command(url),
        Command::Migrate => migrate()?,
    }
    Ok(())
}

fn handle_new_session_file(file_path: Option<String>) -> Result<()> {
    let file_path = file_path.unwrap_or_else(|| format!("{}.yml", Utc::now().format("%Y%m%d-%H%M%S")));
    println!("create {}", file_path);
    fs::write(file_path, "name: session name\n\nuser 1:\n  content: >-\n    TODO\n")?;
    Ok(())
}

fn handle_file_service_command(command: FileServiceCommand) {
    // TODO do not actually print a Debug display
    println!("file service {:?}", command);
}
fn handle_web_search_command(command: WebSearchCommand) {
    // TODO do not actually print a Debug display
    println!("web search {:?}", command);
}
fn handle_web_fetch_command(url: String) {
    // TODO do not actually print a Debug display
    println!("web fetch {}", url);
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

fn get_thread_to_fork(session: &Session, message_id: Option<usize>) -> Result<Vec<usize>> {

    let Some(message_id) = message_id else {
        bail!("explicit message id is required to fork");
    };
    let Some(message) = session.try_get(message_id) else {
        bail!("message id {} not found", message_id);
    };
    // must be user or incomplete assistant message
    // condition is not (user or incompelte assistant message)
    // = !(user || (assistant && has tool use))
    // = !user && (!assistant || !has tool use)
    // = (!user && !assistant) || (!user && !has tool use)
    // = system || ((system || assistant) && !has tool use)
    // = system || (system && !has tool use) || (assistant && !has tool use), while system always !hastooluse, and the last part is .iscompleteturn
    // = system || .is_complete_turn
    if message.role.is_system() || message.is_complete_turn() {
        bail!("forking message id must be user message or incomplete assistant message")
    }
    let mut thread = vec![message.id];
    let mut cursor = message;
    while let Some(parent_id) = cursor.parent_id {
        cursor = session.get(parent_id); // unwrap: validated parent_id exists
        thread.push(cursor.id);
    }
    // don't forget to reverse
    thread.reverse();
    Ok(thread)
}
fn find_thread(session: &Session, thread_indicator: Option<usize>) -> Result<Vec<usize>> {

    // find single incomplete thread
    // if no thread indicator, all threads in the session must have exactly 1 incomplete
    // if have thread indicator, all thread containing the message id must have exactly 1 incomplete
    let mut incomplete_threads = Vec::new();
    let starting_messages = if let Some(message_id) = thread_indicator {
        let indicator = session.try_get(message_id)
            .ok_or_else(|| anyhow::anyhow!("message id {} not found", message_id))?;
        vec![indicator]
    } else {
        session.messages.iter().filter(|m| m.parent_id.is_none()).collect()
    };
    // already validated there is no loop in any parent message relationship
    // any message have at most 1 parent message, the trees rooted with these messages won't overlap
    for start_message in starting_messages {
        // collect path for start message if it is not absolute root
        let mut start_message_path = vec![start_message.id];
        let mut cursor = start_message;
        while let Some(parent_id) = cursor.parent_id {
            cursor = session.get(parent_id); // unwrap: validated parent_id exists
            start_message_path.push(cursor.id);
        }
        // don't forget to reverse
        start_message_path.reverse();
        // and then bfs without recursion
        let mut stack = vec![(start_message, start_message_path)];
        while let Some((current, path)) = stack.pop() {
            let child_messages = session.messages.iter()
                .filter(|m| m.parent_id == Some(current.id)).collect::<Vec<_>>();
            if child_messages.is_empty() {
                // conditionally push here is easier than filter later
                if !current.is_complete_turn() { incomplete_threads.push(path); }
            } else {
                stack.extend(child_messages.into_iter().map(|m| (m, { let mut p = path.clone(); p.push(m.id); p })));
            }
        }
    }
    
    let given = if thread_indicator.is_some() { " given thread indicator message id" } else { "" };
    if incomplete_threads.is_empty() {
        bail!("cannot determine which thread to run{} because all threads are completed", given);
    } else if incomplete_threads.len() > 1 {
        println!("incomplete threads:");
        incomplete_threads.iter().for_each(|t| println!("  {}", t.iter().map(|id| id.to_string()).collect::<Vec<_>>().join("<")));
        bail!("cannot determine which thread to run{} because multiple threads are incompleted", given);
    }
    // unwrap: validated length
    Ok(incomplete_threads.pop().unwrap())
}

fn prepare_file_blocks(session: &Session, workspace: &Path, thread: &[usize]) -> Result<Vec<llm::FileContent>> {
    let mut results = Vec::<llm::FileContent>::new();
    for &message_id in thread {
        let message = session.get(message_id);
        for (block_index, block) in message.content.iter().enumerate() {
            let ContentBlock::File(block) = block else { continue };
            // skip file id and url
            let (FileContentBlock::InlineImage{ path: input_path, upload_config: _ }
                | FileContentBlock::InlineDocument { path: input_path, upload_config: _ }) = block else { continue };
            let is_image = matches!(block, FileContentBlock::InlineImage{..});

            // TODO upload files
            // if let Some(upload_config) = &block.upload_config {}

            // not allow duplicate path in a thread, not care different literal value point to the same item
            if results.iter().any(|r| &r.path == input_path) {
                bail!("message[{}].content[{}]: duplicate path {} in thread", message.id, block_index, input_path);
            }
            let file_path = workspace.join(&input_path);
            let content = fs::read(&file_path).with_context(|| format!("failed to read {}", file_path.display()))?;
            let Some(inferred_type) = infer::get(&content) else {
                bail!("message[{}].content[{}]: cannot infer file type from content? the file may be corrupted?", message.id, block_index);
            };
            if is_image {
                let inferred_media_type = inferred_type.mime_type();
                if !matches!(inferred_media_type, "image/jpeg" | "image/png" | "image/gif" | "image/webp") {
                    bail!("message[{}].content[{}]: unsupported media type {}", message.id, block_index, inferred_media_type);
                }
                let inferred_extension = inferred_type.extension();
                let actual_extension = file_path.extension().and_then(|v| v.to_str()).unwrap_or("");
                if inferred_extension != actual_extension {
                    // this is a warning
                    println!("message[{}].content[{}]: inferred ext is not same as actual ext? {} != {}", message.id, block_index, inferred_extension, actual_extension);
                }
                results.push(llm::FileContent { path: input_path.clone(), media_type: inferred_media_type, content });
            } else {
                let inferred_category = inferred_type.matcher_type();
                let inferred_media_type = inferred_type.mime_type();
                if inferred_category != infer::MatcherType::Text {
                    bail!("message[{}].content[{}]: unsupported media type {}", message.id, block_index, inferred_media_type);
                }
                // unify text media types to text/plain according to api schema
                results.push(llm::FileContent { path: input_path.clone(), media_type: "text/plain", content });
            }
        }
    }
    Ok(results)
}

async fn run(session_file_path: PathBuf, command: RunCommand) -> Result<()> {
    let session_file_path = fs::canonicalize(session_file_path)?;
    println!("input path {}", session_file_path.display());

    let mut session_text = fs::read_to_string(&session_file_path)?;
    let mut session = text_repr::from_str(&session_text)?;
    println!("read session {}", session.name);

    let mut thread = if command.fork {
        get_thread_to_fork(&session, command.message_id)?
    } else {
        find_thread(&session, command.message_id)?
    };

    let mut workspace = session_file_path.parent().unwrap().to_owned();
    // push session.workspace into session file parent directory, works for both
    // explicit absolute path (project directory known but session file may move)
    // or explicit relative path (session file is part of project directory while project directory may move)
    if let Some(explicit_workspace) = &session.workspace { workspace.push(explicit_workspace); }
    let workspace = fs::canonicalize(workspace)?;

    // this is currently immutable, will not add new file content block in the middle of a turn
    let files = prepare_file_blocks(&session, &workspace, &thread)?;

    /* THE LOOP */ loop {
        // unwrap: thread is not empty
        // unwrap: id in thread all comes from real message object's id
        let current_message = session.get(*thread.last().unwrap());
        println!("run message {}", current_message);

        let tool_use_blocks = if current_message.role.is_assistant() {
            current_message.content.iter()
                .filter_map(|b| match b { ContentBlock::ToolUse(r#use) => Some(r#use), _ => None }).collect()
        } else if /* is user && */ let Some(parent_id) = current_message.parent_id {
            // unwrap: validated parent id exist
            let parent_message = session.get(parent_id);
            parent_message.content.iter().filter_map(|b| match b {
                ContentBlock::ToolUse(r#use) if !current_message.content.iter()
                    .any(|b| matches!(b, ContentBlock::ToolResult(result) if r#use.id == result.id)) => Some(r#use),
                _ => None,
            }).collect()
        } else /* user and no parent message, that goes to llm step */ {
            Vec::new()
        };

        let result_message = if tool_use_blocks.is_empty() { // run llm step            
            let Ok(api_key) = std::env::var("HUAN_API_KEY") else { bail!("missing env var HUAN_API_KEY"); };
            llm::send(llm::RunParameters {
                session: &session,
                default_model_name: "deepseek-flash",
                base_url: command.base_url.as_deref().unwrap_or("https://api.deepseek.com/anthropic"),
                api_key: &api_key,
                dry: !command.not_dry,
                thread: thread.iter().map(|&id| session.get(id)).collect(),
                files: &files,
            }).await?
        } else { // run tool call step
            let api_key = std::env::var("HUAN_API_KEY").map(|v| v.to_string()).ok();
            println!("workspace: {}", workspace.display());

            let results = futures::future::try_join_all(tool_use_blocks.into_iter().map(|block|
                tools::dispatch(tools::DispatchParameters { workspace: &workspace, api_key: api_key.as_deref(), dry: !command.not_dry, block })
            )).await?;
            if !command.not_dry {
                None
            } else {
                let result_message_id = if current_message.role.is_user() {
                    // magically assign current message id to result message for incomplete tool-result message
                    // so that can process in memory state in later mutate stage, while results in a duplicate id
                    // in text representation which will cause validation error if you forget to manually merge them
                    current_message.id
                } else {
                    session.messages.iter().map(|m| m.id).max().unwrap() + 1
                };
                Some(Message {
                    id: result_message_id,
                    parent_id: Some(current_message.id),
                    role: session::Role::User,
                    content: results.into_iter().filter_map(|x| x).map(ContentBlock::ToolResult).collect(),
                    request_config: None,
                    response_metadata: None,
                })
            }
        };

        let Some(result_message) = result_message else {
            println!("this is dry run, use --not-dry to actually run");
            return Ok(());
        };
        println!("result message {}", result_message);
        
        let result_message_text = result_message.to_string()?;
        session_text.push('\n');
        session_text.push_str(&result_message_text);
        match fs::write(&session_file_path, &session_text) {
            Ok(_) => println!("append session {}", session_file_path.display()),
            // write failure should abort
            Err(e) => { println!("result message\n{}", result_message_text); bail!("failed to write file? {}", e); }
        }

        if current_message.role.is_user() && result_message.role.is_user() {
            println!("this step completes incompleted tool-result message, for now you have to manually merge them");
            // no update to thread and modify existing message
            let current_message_id = current_message.id;
            let current_message = session.messages.iter_mut().find(|m| m.id == current_message_id).unwrap();
            current_message.content.extend(result_message.content);
        } else {
            thread.push(result_message.id);
            session.messages.push(result_message);
        }

        // unwrap: just pushed
        if session.messages.last().unwrap().is_complete_turn() {
            println!("end turn"); break;
        }
        print!("Continue? ");
        std::io::stdout().flush()?; // don't forget print without newline need flush
        let mut cli_input = String::new();
        std::io::stdin().read_line(&mut cli_input)?;
        if !matches!(cli_input.trim(), "Y" | "y") { println!("user cancel"); break; }
    }
    Ok(())
}
