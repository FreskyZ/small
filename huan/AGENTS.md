# AGENTS.md

huan is a minimal cli ai agent.

## File Structure

major files and directories

- `src`: main source code directory
- `src/main.rs`: program entry
- `src/session.rs`: in memory session data types
- `src/text_repr.rs`: deseserialize from session text representation or serialize partial information into text representation
- `src/llm.rs`: interact with llm conversation api
- `src/handler.rs`: builtin tool call definitions and handlers
- `docs`: project documents
- `script`: utility scripts

exclude these files and directories

- some scripts use nodejs and python, exclude their directories like `node_modules` and `.venv`
- log files `request.json` and `response.log`, do not read your own conversation history recursively
- `.env` and similar environment variable files

## Commands

- Use normal commands for a rust project, like `cargo build`, `cargo test` and `cargo run`.
- The main project directory `/work/huan` is a subdirectory in local git repository `/work`,
  use directory filter for git commands, like `git status /work/huan` and `git log -- /work/huan`

## Invariants

These rules applies to the agent that builds from source code in this project, not applies to the agent
that's reading this agents.md and developing source code in this project.

- The program works with single text session file only, do not store state in other files and databases,
  do not load prompts, instructions and personalities outside of current workspace.
- The session text file is an YAML file, it is read and edited by human, keep the structure simple and shallow,
  use kebab-case keys, trade complexity with information density on screen, e.g. message type and id is represented
  as `user 2>1` in key instead of `role: user\nid: 2\nparent-id: 1` occupying 3 short lines.
- Do not be too defensive to evil users or malicious llm api providers that increases too much complexity or
  degrades too much readability.
