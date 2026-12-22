# AGENTS.md

huan is a minimal cli ai agent.

## File Structure

major files and directories

- `src/main.rs`: program entry
- `src/session.rs`: in memory session data types
- `src/cortex.rs`: connect with llm conversation api
- `src/tools/`: builtin tool call definitions and handlers
- `src/agent.rs`: detailed logics about agentic loop
- `docs/`: project documents
- `script/`: utility scripts

exclude these files and directories

- some scripts use nodejs and python, exclude their directories like `node_modules` and `.venv`
- `.env` and similar environment variable files
- `.agents` directory contains some of the raw conversation histories, don't read them directly

## Commands

- Use normal commands for a rust project, like `cargo build`, `cargo test` and `cargo run`.
- The main project directory `/work/huan` is a subdirectory in local git repository `/work`,
  use directory filter for git commands, like `git status /work/huan` and `git log -- /work/huan`
