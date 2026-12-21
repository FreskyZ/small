use std::{io::Write as _, path::Path};
use std::fs;
use std::path::PathBuf;
use anyhow::{Context as _, Result, bail};
use chrono::Utc;
use clap::Parser as _;
use crate::session::{Ancestors, ContentBlock, Message, MessageId, Session};

mod session;
mod sse;
mod tools;
mod cortex;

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

#[tokio::main]
async fn main() -> Result<()> {
    let command = CommandParser::parse();
    match command.command {
        Command::New{ file_path } => handle_new_session_file(file_path)?,
        Command::Run{ file_path, command } => run(file_path, command).await?,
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

fn get_thread(session: &Session, message_id: Option<usize>, fork_message_id: Option<usize>) -> Result<Vec<MessageId>> {

    let thread_tail = if let Some(message_id) = fork_message_id {
        let Some(message_id) = MessageId::new(message_id) else { bail!("invalid message id {}", message_id) };
        let Some(message) = &session.messages[message_id.get()] else { bail!("fork message id {} not found", message_id) };
        // input message id may be a system message
        if message.role.is_system() || message.is_complete_turn() {
            bail!("fork message id must be user message or incomplete assistant message");
        }
        // and the current known segment of thread is the message id
        vec![message_id]
    } else {
        // remainings: (node: message id, path: message id[])[]
        let mut remainings = if let Some(message_id) = message_id {
            let Some(message_id) = MessageId::new(message_id) else { bail!("invalid message id {}", message_id) };
            let Some(message) = &session.messages[message_id.get()] else { bail!("message id {} not found", message_id) };
            // input message id may be a system message
            if message.role.is_system() { bail!("cannot select a system message"); }
            vec![(message_id, vec![message_id])]
        } else {
            // don't forget to exclude system message, and assistant message must have parent id, so filter by is user
            session.messages.iter().filter_map(|m| m.as_ref())
                .filter(|m| m.role.is_user() && m.parent_id.is_none()).map(|m| (m.id, vec![m.id])).collect()
        };
        let mut candidates = Vec::new();
        while let Some((node, path)) = remainings.pop() {
            let mut has_child = false;
            for child in session.messages.iter().filter_map(|m| m.as_ref()).filter(|m| m.parent_id == Some(node)) {
                has_child = true;
                let mut child_path = path.clone();
                child_path.push(child.id);
                remainings.push((child.id, child_path));
            }
            if !has_child {
                // unwrap: node is always valid
                let message = session.messages[node.get()].as_ref().unwrap();
                // walk though message tree start from non-system message will not result in system message
                if !message.is_complete_turn() { candidates.push(path); }
            }
        }
        let given = if message_id.is_some() { " given thread indicator message id" } else { "" };
        if candidates.is_empty() {
            bail!("cannot determine which thread to run{} because all threads are completed", given);
        } else if candidates.len() > 1 {
            println!("candidate threads:");
            candidates.iter().for_each(|t| println!("  {}", t.iter().map(|id| id.to_string()).collect::<Vec<_>>().join("<")));
            bail!("cannot determine which thread to run{} because multiple threads are incompleted", given);
        }
        candidates.pop().unwrap() // unwrap: validated length
    };

    // thread_tail is not empty because branch 1 must have 1 element,
    // branch 2 data get from remainings path, which path start from length 1 and will only append
    let mut thread = Ancestors::new(&session.messages, thread_tail[0]).map(|m| m.id).collect::<Vec<_>>();
    thread.reverse();
    // don't forget ancestors iterator include the input message id
    thread.extend(thread_tail.into_iter().skip(1));
    Ok(thread)
}

fn prepare_attachment_blocks(session: &Session, workspace: &Path, thread: &[MessageId]) -> Result<Vec<cortex::FileContent>> {
    let mut results = Vec::<cortex::FileContent>::new();
    for &message_id in thread {
        let Some(message) = &session.messages[message_id.get()] else { continue };
        for (block_index, block) in message.content.iter().enumerate() {
            let ContentBlock::Attachment(block) = block else { continue };
            // skip file id and url
            if block.file_id.is_some() || block.url.is_some() { continue };
            let Some(input_path) = &block.file_path else { bail!("all fields are empty?") };

            // not allow duplicate path in a thread, not care different literal value point to the same item
            if results.iter().any(|r| &r.path == input_path) {
                bail!("message[{}].content[{}]: duplicate path {} in thread", message.id, block_index, input_path);
            }
            let file_path = workspace.join(input_path);
            let content = fs::read(&file_path).with_context(|| format!("failed to read {}", file_path.display()))?;
            if block.kind.is_image() {
                let Some(inferred_type) = infer::get(&content) else {
                    bail!("message[{}].content[{}]: cannot infer file type from content? the file may be corrupted?", message.id, block_index);
                };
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
                results.push(cortex::FileContent { path: input_path.clone(), media_type: inferred_media_type, content });
            } else {
                // the `infer` crate don't work with generic plain text, it only checks text files with special headers, like <DOCTYPE, <?xml and #!
                // validate utf8 instead
                if str::from_utf8(&content).is_err() {
                    bail!("message[{}].content[{}]: currently require valid utf8 for inline document files", message.id, block_index);
                }
                results.push(cortex::FileContent { path: input_path.clone(), media_type: "text/plain", content });
            }
        }
    }
    Ok(results)
}

async fn run(session_file_path: PathBuf, command: RunCommand) -> Result<()> {
    let session_file_path = fs::canonicalize(session_file_path)?;
    println!("input path {}", session_file_path.display());

    let mut session_text = fs::read_to_string(&session_file_path)?;
    let mut session: Session = session_text.parse()?;
    println!("read session {}", session.name);

    let mut workspace = session_file_path.parent().unwrap().to_owned();
    // push session.workspace into session file parent directory, works for both
    // explicit absolute path (project directory known but session file may move)
    // or explicit relative path (session file is part of project directory while project directory may move)
    if let Some(explicit_workspace) = &session.workspace { workspace.push(explicit_workspace); }
    let workspace = fs::canonicalize(workspace)?;
    println!("workspace {}", workspace.display());

    // determine a message linked list to run
    let mut thread = get_thread(&session, command.message_id, command.fork_message_id)?;

    // this is currently immutable, will not add new file content block in the middle of a turn
    let inline_files = prepare_attachment_blocks(&session, &workspace, &thread)?;

    /* THE LOOP */ loop {
        // unwrap: thread is not empty
        // unwrap: id in thread all comes from real message object's id
        let current_message = session.messages[thread.last().unwrap().get()].as_ref().unwrap();
        println!("run message {}", current_message);

        let tool_use_blocks = if current_message.role.is_assistant() {
            current_message.content.iter()
                .filter_map(|b| match b { ContentBlock::ToolUse(r#use) => Some(r#use), _ => None }).collect()
        } else if /* is user && */ let Some(parent_id) = current_message.parent_id {
            // unwrap: validated parent id exist
            let parent_message = session.messages[parent_id.get()].as_ref().unwrap();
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
            cortex::send(cortex::RunParameters {
                session: &session,
                default_model_name: "deepseek-flash",
                base_url: command.base_url.as_deref().unwrap_or("https://api.deepseek.com/anthropic"),
                api_key: &api_key,
                dry: !command.not_dry,
                thread: &thread,
                files: &inline_files,
            }).await?
        } else { // run tool call step
            let api_key = std::env::var("HUAN_API_KEY").map(|v| v.to_string()).ok();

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
                    // if you can always maintain session.messages max index == max message id, use this is enough for new id
                    MessageId::new(session.messages.len()).unwrap()
                };
                Some(Message {
                    id: result_message_id,
                    parent_id: Some(current_message.id),
                    system_message_ids: Vec::new(),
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
        let end_turn = result_message.is_complete_turn();
        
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
            break;
        } else {
            thread.push(result_message.id);
            // if you can always maintain session.messages max index == max message id, use this is enough for saving new message
            session.messages.push(Some(result_message));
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
