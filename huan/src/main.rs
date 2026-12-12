use std::{fs, path::PathBuf};
use anyhow::{Result, bail};
use chrono::Utc;
use clap::Parser as _;
use serde::Deserialize;

mod session;
mod text_repr;
mod sse;
mod handler;
mod llm;

#[derive(Deserialize)]
struct Config {
    #[serde(rename = "data-directory")]
    data_directory: PathBuf,
}

#[derive(clap::Parser, Debug)]
#[command(name = "huan", about = "huan cli")]
struct Command {
    #[arg(short, long, help = "config file", value_name = "PATH", env = "HUAN_CONFIG", default_value = "huan.yml")]
    config: PathBuf,
    #[arg(long, help = "do not print active config path if environment variable \
            is set (the hint may help you diagnose unexpectedly used config path)")]
    no_implicit_config_hint: bool,
    #[command(subcommand)]
    kind: CommandKind,
}
#[derive(clap::Subcommand, Debug)]
enum CommandKind {
    #[command(about = "new session file in configured data directory")]
    New,
    #[command(about = "run one step: one chat completion or request response roundtrip, or run tools in one message")]
    Step {
        #[arg(long, help = "workspace directory for fs tools", env = "HUAN_WORKSPACE")]
        workspace: Option<String>,
        file_name: String,
        #[arg(long)]
        not_dry: bool,
    },
    #[command(about = "migrate something")]
    Migrate,
}

fn create_session(config: &Config) -> Result<()> {
    let datetime = Utc::now().format("%Y%m%d-%H%M%S");
    let file_path = config.data_directory.join(format!("{}.yml", datetime));
    println!("create {}", file_path.display());
    fs::write(file_path, "name: name\n\nuser 1:\n  content: >-\n    TODO\n\nrequest:\n  message-id: 1\n")?;
    Ok(())
}

async fn step(config: &Config, workspace: Option<&str>, file_name: &str, dry: bool) -> Result<()> {
    let file_path = config.data_directory.join(file_name);
    println!("step {}", file_path.display());

    let session_original_content = fs::read_to_string(&file_path)?;
    let (session, request_config) = text_repr::from_str(&file_path.to_string_lossy(), &session_original_content)?;
    println!("{}", session);
    let Some(request_config) = request_config else { bail!("missing request config, exit"); };
    println!("{}", request_config);

    // unwrap: validated request config message id exist
    let request_message = session.messages.iter().find(|m| m.id == request_config.message_id).unwrap();

    let result_message = if request_message.role.is_user() {
        let Ok(api_key) = std::env::var("HUAN_API_KEY") else {
            bail!("env var HUAN_API_KEY missing");
        };
        llm::run(llm::RequestParameters{ dry, api_key, session: &session, config: request_config }).await?
    } else if request_message.role.is_assistant() && request_message.content.iter().any(|b| b.is_tool_use()) {
        handler::run(workspace, &session, request_config)?
    } else {
        bail!("request config message id is an assistant message but don't have tool use blocks?")
    };

    let result_message = text_repr::to_string(&result_message)?;
    let output_content = format!("{}\n{}", session_original_content, result_message);
    println!("write {}", file_path.display());
    fs::write(file_path, output_content)?;
    Ok(())
}

fn migrate() -> Result<()> {
    println!("migrate");

    let mut session_count = 0;
    let mut message_count = 0;
    let mut character_count = 0;
    for entry in fs::read_dir("/data/huan-data")? {
        let entry = entry?;
        let entry_path = entry.path();
        let file_name = entry_path.file_stem().unwrap().to_str().unwrap();
        // this is enough for directory content currently
        if file_name.len() == 15 && file_name.as_bytes()[8] == b'-' {
            let original_content = fs::read_to_string(&entry_path)?;
            println!("{}", file_name);
            let (session, _request_config) = text_repr::from_str(file_name, &original_content)?;
            // println!("{}", session);
            // if let Some(request_config) = request_config {
            //     println!("{}", request_config);
            // }
            session_count += 1;
            message_count += session.messages.len();
            for message in &session.messages {
                for block in &message.content {
                    if let crate::session::ContentBlock::Text{ value, .. } = block {
                        character_count += value.len();
                    } else if let crate::session::ContentBlock::Thinking{ value, .. } = block {
                        character_count += value.len();
                    }
                }
            }
        }
    }
    println!("{} {} {}", session_count, message_count, character_count);

    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let command = Command::parse();
    println!("command {:?}", command);
    if !command.no_implicit_config_hint && std::env::var_os("DOKI_CONFIG").is_some() {
        println!("use config path {}", command.config.display());
    }
    let config_original_content = fs::read_to_string(&command.config)?;
    let config: Config = serde_yaml_ng::from_str(&config_original_content)?;
    println!("config data directory {}", config.data_directory.display());

    match command.kind {
        CommandKind::New => create_session(&config)?,
        CommandKind::Step{ workspace, file_name, not_dry } => step(&config, workspace.as_deref(), &file_name, !not_dry).await?,
        CommandKind::Migrate => migrate()?,
    }
    Ok(())
}
