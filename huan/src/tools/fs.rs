use std::fmt::Write as _;
use std::path::PathBuf;
use anyhow::{bail, Result, Context as _};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};

use super::MAX_CONTENT_BYTES;
use super::schema::{ToolDefinition, JsonSchema};
use super::schema::{ToolRunContext, ToolRunResult, Tool};

#[derive(Deserialize)]
pub struct ReadFileInput {
    pub path: String,
    // deserialize will assign None for Option fields, the name "skip_serializing" already tells you it's serializing attribute
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}
pub struct ReadFileTool;
impl Tool for ReadFileTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "read",
        description: "Read contents of a file. Use limit and offset to restrict read range, default to read beginning 1000 lines of content.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to read.")),
            ("limit", JsonSchema::number("Lines to read from the file.")),
            ("offset", JsonSchema::number("Beinning lines to skip.")),
        ], &["path"]),
    };
    type Input = ReadFileInput;
    async fn run(ctx: ToolRunContext<'_>, input: ReadFileInput) -> Result<Option<ToolRunResult>> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // canonicalize ., .. and symlinks, checks file exist by the way
        let file_path = tokio::fs::canonicalize(&file_path).await
            .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
        // should use other mechanism to block reading of sensitive files
        // if !file_path.starts_with(ctx.workspace) {
        //     bail!("cannot read file out of workspace");
        // }
        let file_metadata = tokio::fs::metadata(&file_path).await
            .with_context(|| format!("failed to stat file {}", file_path.display()))?;
        if !file_metadata.is_file() {
            bail!("{} is not a regular file", file_path.display())
        }

        let offset = input.offset.unwrap_or(0);
        let limit = input.limit.unwrap_or(1000);
        if limit == 0 {
            bail!("limit {} out of range", limit);
        }

        let file = tokio::fs::File::open(&file_path).await
            .with_context(|| format!("failed to open file {}", file_path.display()))?;
        let mut reader = tokio::io::BufReader::new(file);

        let mut skipped_lines = 0;
        // use this capacity assume text files normally wrap before screen width
        let mut skipped_buffer = String::with_capacity(200);
        while skipped_lines < offset {
            skipped_buffer.clear();
            match reader.read_line(&mut skipped_buffer).await {
                // offset out of range
                Ok(0) => return Ok(Some(ToolRunResult::text(format!(
                    "---\nRead {} out of range, file contains {} lines of content.\n---",
                    file_path.display(), skipped_lines)))),
                Ok(_) => skipped_lines += 1,
                // this may happen when e.g. invalid utf8
                Err(e) => bail!("failed to read file {}: {}", file_path.display(), e),
            }
        }

        let mut read_lines = 0;
        let mut read_result = String::new();
        let mut read_to_end = false;
        for _ in 0..limit {
            match reader.read_line(&mut read_result).await {
                Err(e) => bail!("failed to read file {}: {}", file_path.display(), e),
                Ok(0) => { read_to_end = true; break; },
                Ok(_) => { read_lines += 1; if read_result.len() > MAX_CONTENT_BYTES { break; } },
            }
        }

        // if it exactly read last line, should report as reach end of file
        // I guess this may be encountered when ai run some commands to get line count and read exactly to end
        if !read_to_end {
            let mut remaining_buffer = [0];
            match reader.read(&mut remaining_buffer).await {
                Err(e) => bail!("failed to read file {}: {}", file_path.display(), e),
                Ok(0) => read_to_end = true,
                Ok(_) => {} // really have something more
            }
        }

        let mut front_matter = String::new();
        front_matter.push_str("---\n");
        // do not display "read lines 1 to 0" for empty file
        if skipped_lines + read_lines == 0 {
            writeln!(&mut front_matter, "Read {}, file is empty.", file_path.display())?;
        } else {
            writeln!(&mut front_matter, "Read {} lines {} to {}{}.",
                file_path.display(), skipped_lines + 1, skipped_lines + read_lines,
                if read_to_end { ", end of file" } else { ", did not reach end of file" })?;
        }
        if read_result.len() > MAX_CONTENT_BYTES {
            // don't forget code point boundary!
            read_result.truncate(read_result.floor_char_boundary(MAX_CONTENT_BYTES));
            front_matter.push_str("Truncate content at 100kb boundary.\n");
        }
        front_matter.push_str(if skipped_lines + read_lines == 0 { "---" } else { "---\n" });

        // read file don't dry, but should display something
        if ctx.dry {
            println!("read {} skipped {} read {}", file_path.display(), skipped_lines, read_lines);
        }
        Ok(Some(ToolRunResult::text(format!("{}{}", front_matter, read_result.trim_ascii()))))
    }
}

// write file is create or overwrite
#[derive(Deserialize)]
pub struct WriteFileInput {
    pub path: String,
    pub content: String,
}
pub struct WriteFileTool;
impl Tool for WriteFileTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "write",
        // can you notice why write is searched when model search_tools for read?
        description: "Write contents to a file. The file is created if not exist, truncated if already exist, parent directories are created if not exist.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to write.")),
            ("content", JsonSchema::string("The content to write.")),
        ], &["path", "content"]),
    };
    type Input = WriteFileInput;
    async fn run(ctx: ToolRunContext<'_>, input: WriteFileInput) -> Result<Option<ToolRunResult>> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // std::fs::canonicalize do not work on file not exist
        // std::path::absolute do not work with .. in posix systems,
        // the correct answer is directly reject ..
        if file_path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            bail!("not allow parent path component '..' in provided path");
        } else if !file_path.starts_with(ctx.workspace) {
            bail!("cannot write file out of workspace");
        }
        if let Some(parent_path) = file_path.parent() {
            tokio::fs::create_dir_all(parent_path).await.with_context(||
                format!("failed to create parent directory {}", parent_path.display()))?;
        }

        if input.content.len() > MAX_CONTENT_BYTES {
            bail!("content size exceeds limit 100kb");
        }

        if ctx.dry {
            println!("will write file {}\n{}", file_path.display(), input.content);
            return Ok(None);
        }
        let mut file = tokio::fs::File::create(&file_path).await?;
        file.write_all(input.content.as_bytes()).await
            .with_context(|| format!("failed to write file {}", file_path.display()))?;
        // canonicalize after write
        let result_file_path = tokio::fs::canonicalize(&file_path).await
            .with_context(|| format!("failed to resolve path {} after write", file_path.display()))?;
        if !result_file_path.starts_with(ctx.workspace) {
            bail!("how do you achieve this?"); // by TOCTOU, create symlink after validation before write
        }

        Ok(Some(ToolRunResult::text(format!(
            "Write to {} with {} bytes of content.", result_file_path.display(), input.content.len()))))
    }
}

// edit file replace content in an existing file
#[derive(Deserialize)]
pub struct Replacement {
    pub old: String,
    pub new: String,
}
#[derive(Deserialize)]
pub struct EditFileInput {
    pub path: String,
    pub edits: Vec<Replacement>,
}
pub struct EditFileTool;
impl Tool for EditFileTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "edit",
        description: concat!(
            "Edit a single file using exact text replacement. Every edits[].old must match a unique, non-overlapping region of the original file.",
            "If two changes affect the same block or nearby lines, merge them into one edit instead of emitting overlapping edits. ",
            "Do not include large unchanged regions just to connect distant changes.",
        ),
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to edit.")),
            ("edits", JsonSchema::array(
                "Sequence of edits.",
                &JsonSchema::object(&[
                    ("old", JsonSchema::string("The exact content to replace.")),
                    ("new", JsonSchema::string("The content to write.")),
                ], &["old", "new"]))),
        ], &["path", "edits"]),
    };
    type Input = EditFileInput;
    async fn run(ctx: ToolRunContext<'_>, input: EditFileInput) -> Result<Option<ToolRunResult>> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        } else if input.edits.is_empty() {
            bail!("edits cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // canonicalize ., .. and symlinks, checks file exist by the way
        let file_path = tokio::fs::canonicalize(&file_path).await
            .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
        if !file_path.starts_with(ctx.workspace) {
            bail!("cannot edit file out of workspace");
        }
        let file_metadata = tokio::fs::metadata(&file_path).await
            .with_context(|| format!("failed to stat file {}", file_path.display()))?;
        if !file_metadata.is_file() {
            bail!("{} is not a regular file", file_path.display())
        }

        for (edit_index, edit) in input.edits.iter().enumerate() {
            if edit.old.is_empty() {
                bail!("edits[{}].old cannot be empty", edit_index);
            } else if edit.old.len() > MAX_CONTENT_BYTES {
                bail!("original text too long, how do you construct such length in a tool call?");
            } else if edit.new.is_empty() {
                bail!("edits[{}].new cannot be empty", edit_index);
            } else if edit.new.len() > MAX_CONTENT_BYTES {
                bail!("replacement text too long, how do you construct such length in a tool call?");
            }
        }

        let original_content = tokio::fs::read_to_string(&file_path).await
            .with_context(|| format!("failed to read file {}", file_path.display()))?;

        // collect regions against the original content, since edits never touch each other
        // (match begin position, match end position, new content)[]
        let mut regions: Vec<(usize, usize, &str)> = Vec::with_capacity(input.edits.len());
        for (edit_index, edit) in input.edits.iter().enumerate() {
            let Some(match_start_position) = original_content.find(&edit.old) else {
                bail!("edits[{}].old not found in original content of file {}", edit_index, file_path.display());
            };
            let match_end_position = match_start_position + edit.old.len();
            // unwrap:
            // returned first_position is at char boundary, and the following content
            // is exactly same as old content, so add them still result in a char boundary
            if original_content[match_end_position..].find(&edit.old).is_some() {
                bail!("edits[{}].old appear multiple times in original content of file {}", edit_index, file_path.display());
            }
            regions.push((match_start_position, match_end_position, &edit.new));
        }

        // sorted by start, check consecutive regions do not overlap: end must be <= next start
        regions.sort_by_key(|region| region.0);
        // windows is a slice function, cannot .enumerate().windows()
        if regions.windows(2).any(|w| w[0].1 > w[1].0) {
            bail!("edits overlap in original content of file {}, merge overlapping edits into one", file_path.display());
        }

        // validation complete, end dry run here
        if ctx.dry {
            println!("will edit file {}", file_path.display());
            for edit in &input.edits {
                println!("----- OLD -----\n{old}\n---------------\nOLD ^^^ vvv NEW\n---------------\n{new}\n----- NEW -----",
                    old=edit.old, new=edit.new);
            }
            return Ok(None);
        }

        // concat segments in one batch: reserve once, append slices and replacements, no per-iteration allocation
        let new_total_length = input.edits.iter().map(|edit| edit.new.len()).sum::<usize>();
        let old_total_length = input.edits.iter().map(|edit| edit.old.len()).sum::<usize>();
        let mut new_content = String::with_capacity(original_content.len() + new_total_length - old_total_length);
        let mut last_end_position = 0;
        for (match_start_position, match_end_position, new_text) in regions {
            new_content.push_str(&original_content[last_end_position..match_start_position]);
            new_content.push_str(new_text);
            last_end_position = match_end_position;
        }
        new_content.push_str(&original_content[last_end_position..]);

        tokio::fs::write(&file_path, &new_content).await
            .with_context(|| format!("failed to write file {}", file_path.display()))?;
        Ok(Some(ToolRunResult::text(format!("Edit {} replace {} batches of content.", file_path.display(), input.edits.len()))))
    }
}

#[derive(Deserialize)]
pub struct GlobFileInput {
    pub path: Option<String>,
    pub pattern: String,
}
pub struct GlobFileTool;
impl Tool for GlobFileTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "glob",
        description: concat!(
            "Find files, not directories, whose paths match a glob pattern. Returns up to 100 paths with recently modified first.",
        ),
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("Search root directory.")),
            ("pattern", JsonSchema::string(concat!("Glob pattern to match file paths against (e.g. \"**/*.ts\", \"src/**/*.test.js\"). ",
                "A pattern with no \"/\" matches the basename at any depth (find -name); include a separator to anchor the depth (find -path). ",
                "Use \"{}\" for alternatives, e.g. \"{*.js,*.ts,*.jsx,*.tsx}\"."))),
        ], &["pattern"]),
    };
    type Input = GlobFileInput;
    async fn run(ctx: ToolRunContext<'_>, input: GlobFileInput) -> Result<Option<ToolRunResult>> {
        // also see man glob: https://man7.org/linux/man-pages/man1/find.1.html
        // also see gnu findutils: https://www.gnu.org/software/findutils/manual/find.html

        let search_root = match input.path.as_deref() {
            None => ctx.workspace.to_path_buf(),
            Some("") => bail!("path cannot be empty"),
            Some(path) => ctx.workspace.join(path),
        };
        let search_root = tokio::fs::canonicalize(&search_root).await
            .with_context(|| format!("failed to resolve path {}", search_root.display()))?;
        let root_metadata = tokio::fs::metadata(&search_root).await
            .with_context(|| format!("failed to stat path {}", search_root.display()))?;
        if !root_metadata.is_dir() {
            bail!("search root {} is not a directory", search_root.display());
        }

        if input.pattern.is_empty() {
            bail!("pattern cannot be empty");
        }
        // determine -name or -path
        let match_basename = !input.pattern.contains('/');
        let matcher = globset::GlobBuilder::new(&input.pattern)
            .literal_separator(true) // avoid * and ? matching path separator, why is this default disabled?
            .build()
            .with_context(|| format!("invalid glob pattern {}", input.pattern))?
            .compile_matcher();
        // other variables need move, so clone this for later messages
        let search_root_copy = search_root.clone();

        let matches = tokio::task::spawn_blocking(move || {
            let mut found = Vec::<(PathBuf, walkdir::Metadata, DateTime<Utc>)>::new();
            for entry in walkdir::WalkDir::new(&search_root)
                .max_depth(10).into_iter()                // arbitrary depth limit
                .filter_entry(|entry| !entry.is_hidden()) // hidden files should be hidden files
                .filter_map(|entry| entry.ok())           // when will this happen?
                .filter(|entry| entry.file_type().is_file())
            {
                let path = entry.path();
                // when will this fail on walkdir iterated path?
                // ignore because single file error should not break glob operation
                // follow symlinks here instead of walkdir::follow_links, that does not guard against loops
                let Ok(path) = std::fs::canonicalize(path) else { continue };
                // ignore resolved path outside of search root, get relative path by the way
                let Ok(relative_path) = path.strip_prefix(&search_root) else { continue };
                // hardcode ignore target and node_modules
                if relative_path.components().any(|c| matches!(c.as_os_str().to_str(), Some("target" | "node_modules"))) { continue }

                if (!match_basename && matcher.is_match(relative_path))
                    || (match_basename && path.file_name().is_some_and(|name| matcher.is_match(name)))
                {
                    // when will this fail on walkdir iterated path?
                    // ignore because single file error should not break glob operation
                    let Ok(metadata) = entry.metadata() else { continue };
                    // this expression is long, so calculate in advance
                    let mtime = DateTime::<Utc>::from(metadata.modified().unwrap_or(std::time::UNIX_EPOCH));
                    // take some time to get metadata of all matched entries, take it and print something from it
                    found.push((path, metadata, mtime));
                }
            }
            // most recently modified first, then path for deterministic results
            found.sort_unstable_by(|m1, m2| m2.2.cmp(&m1.2).then_with(|| m1.0.cmp(&m2.0)));
            found.truncate(100);
            found
        }).await.context("failed to join glob task")?;

        // glob file don't dry, but should display something
        if ctx.dry {
            println!("glob pattern {} in {} get {} results", input.pattern, search_root_copy.display(), matches.len());
        }
        let mut result = String::new();
        result.push_str("---\n");
        writeln!(&mut result, "Glob pattern {} in {} get {} results.", input.pattern, search_root_copy.display(), matches.len())?;
        result.push_str("---\n");
        for (path, metadata, mtime) in matches {
            writeln!(&mut result, "{}    {}    {:.3}kb", path.display(), mtime.format("%Y-%m-%d %H:%M:%S"), metadata.len() as f64 / 1024.0)?;
        }
        result.truncate(result.trim_ascii_end().len());
        Ok(Some(ToolRunResult::text(result)))
    }
}
