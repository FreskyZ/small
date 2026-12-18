# AGENTS.md

huan is a minimal cli ai agent.

## File Structure

major files and directories

- `src/main.rs`: program entry
- `src/session.rs`: in memory session data types
- `src/text_repr.rs`: serialize and deserialize for session text format
- `src/llm.rs`: interact with llm conversation api
- `src/tools.rs`: builtin tool call definitions and handlers
- `docs`: project documents
- `script`: utility scripts

exclude these files and directories

- some scripts use nodejs and python, exclude their directories like `node_modules` and `.venv`
- `.env` and similar environment variable files
- `.agents` directory contains some of the raw conversation histories, don't read them directly

## Commands

- Use normal commands for a rust project, like `cargo build`, `cargo test` and `cargo run`.
- The main project directory `/work/huan` is a subdirectory in local git repository `/work`,
  use directory filter for git commands, like `git status /work/huan` and `git log -- /work/huan`

## Invariants

- The session text file is an YAML file, it is read and edited by human, keep the structure simple and shallow
- Do not be too defensive to evil users or malicious llm api providers that increases too much complexity or
  degrades too much readability.
