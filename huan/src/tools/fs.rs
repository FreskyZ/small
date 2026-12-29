use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use anyhow::{bail, Result, Context as _};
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

// // oh good you implement a diff algorithm by hand
// myers diff returning (kind, line) operations with kind ' ', '-', or '+'
fn diff_lines<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(char, &'a str)> {
    let n = old.len();
    let m = new.len();
    let max = n + m;
    let offset = max as isize + 1;
    let mut v = vec![0isize; 2 * max + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();

    'search: for d in 0..=max as isize {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && v[(k - 1 + offset) as usize] < v[(k + 1 + offset) as usize]) {
                v[(k + 1 + offset) as usize]
            } else {
                v[(k - 1 + offset) as usize] + 1
            };
            let mut y = x - k;
            while x < n as isize && y < m as isize && old[x as usize] == new[y as usize] {
                x += 1;
                y += 1;
            }
            v[(k + offset) as usize] = x;
            if x >= n as isize && y >= m as isize {
                break 'search;
            }
            k += 2;
        }
    }

    let mut ops = Vec::new();
    let mut x = n as isize;
    let mut y = m as isize;
    for (d, v) in trace.iter().enumerate().rev() {
        let d = d as isize;
        let k = x - y;
        let prev_k = if k == -d || (k != d && v[(k - 1 + offset) as usize] < v[(k + 1 + offset) as usize]) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = v[(prev_k + offset) as usize];
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push((' ', old[x as usize]));
        }
        if d > 0 {
            if x == prev_x {
                y -= 1;
                ops.push(('+', new[y as usize]));
            } else {
                x -= 1;
                ops.push(('-', old[x as usize]));
            }
        }
        x = prev_x;
        y = prev_y;
    }
    ops.reverse();
    ops
}
// format a line based unified diff, currently only for display
fn format_git_diff(path: &str, original: &str, new: &str) -> String {
    let old_lines = original.split_inclusive('\n').collect::<Vec<_>>();
    let new_lines = new.split_inclusive('\n').collect::<Vec<_>>();
    let ops = diff_lines(&old_lines, &new_lines);
    if ops.iter().all(|(kind, _)| *kind == ' ') {
        return String::new();
    }

    let mut old_prefix = Vec::with_capacity(ops.len() + 1);
    let mut new_prefix = Vec::with_capacity(ops.len() + 1);
    let (mut old_seen, mut new_seen) = (0usize, 0usize);
    for (kind, _) in &ops {
        old_prefix.push(old_seen);
        new_prefix.push(new_seen);
        if *kind != '+' { old_seen += 1; }
        if *kind != '-' { new_seen += 1; }
    }
    old_prefix.push(old_seen);
    new_prefix.push(new_seen);

    let context = 3usize;
    let changed_indices = ops.iter().enumerate()
        .filter(|(_, (kind, _))| *kind != ' ')
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let mut clusters: Vec<(usize, usize)> = Vec::new();
    for change_index in changed_indices {
        if let Some(last_cluster) = clusters.last_mut() {
            if change_index - last_cluster.1 <= 2 * context {
                last_cluster.1 = change_index;
                continue;
            }
        }
        clusters.push((change_index, change_index));
    }

    let mut output = String::new();
    writeln!(&mut output, "diff --git a/{path} b/{path}").unwrap();
    writeln!(&mut output, "--- a/{path}").unwrap();
    writeln!(&mut output, "+++ b/{path}").unwrap();
    for (first_change, last_change) in clusters {
        let start = first_change.saturating_sub(context);
        let end = std::cmp::min(last_change + context + 1, ops.len());
        let old_count = old_prefix[end] - old_prefix[start];
        let new_count = new_prefix[end] - new_prefix[start];
        let old_start = if old_count == 0 { old_prefix[start] } else { old_prefix[start] + 1 };
        let new_start = if new_count == 0 { new_prefix[start] } else { new_prefix[start] + 1 };
        writeln!(&mut output, "@@ -{} +{} @@",
            if old_count == 1 { old_start.to_string() } else { format!("{},{}", old_start, old_count) },
            if new_count == 1 { new_start.to_string() } else { format!("{},{}", new_start, new_count) }).unwrap();
        for (kind, line) in &ops[start..end] {
            output.push(*kind);
            output.push_str(line);
            if !line.ends_with('\n') {
                output.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
    output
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

        let display_path = file_path.strip_prefix(ctx.workspace).unwrap_or(&file_path);
        let diff = format_git_diff(&display_path.display().to_string(), &original_content, &new_content);

        // validation complete, end dry run here
        if ctx.dry {
            println!("will edit file {}", file_path.display());
            print!("{}", diff);
            return Ok(None);
        }

        tokio::fs::write(&file_path, &new_content).await
            .with_context(|| format!("failed to write file {}", file_path.display()))?;
        print!("{}", diff);
        Ok(Some(ToolRunResult::text(format!("Edit {} replace {} batches of content.", file_path.display(), input.edits.len()))))
    }
}

// the standard answer to visit files recursively, collect their metadata and read all these files is grouping
// std::fs operations into one tokio::spawn_blocking invocation, because tokio::fs functions are also wrapping
// std::fs operations inside spawn_blocking, one for each call, and sending too many spawn_blocking calls may
// starve the worker thread pool, which looks like very bad. but to make things balanced, rust lifetime checker
// will randomly throw huge lifetime errors on some short lifetime items as if they are being sent to somewhere
// far away and at that time this function is end and the world will explode! while the spawn_blocking actually
// immediately join to current task and never have that lifetime.
// the correct answer is to use plain tokio::fs operations (don't really goes back to sync because that really
// blocks other async operations), because there is no such issue in this specific program because ai will not
// send 1000_000 tool use blocks in one assistant message and explodes if you don't execute all them with full
// concurrency, and this gains back one of the major benefits of async await syntax, that the async code looks
// very like sync code, without careful explicit task organization to require additional attention from source
// code writers and readers.
//
// UPDATE lifetime explosion also happens when the outside task cancels or drops while the inside task continues
// running, it don't have cascading cancel because it is not possible to cancel the external blocking operations
// in inside task, you need actively send messages into the inner task and contact with os async operation. this
// is one of the things you need to learn after the simple "rust async is not same as nodejs and c#" statement.

enum MatchKind {
    BaseName,
    RelativePath,
}
struct MatchEntry {
    path: PathBuf,
    metadata: walkdir::Metadata,
    mtime: jiff::Timestamp,
}
// read dir recursively with optional matcher, used in both glob and grep
async fn read_dir_recursively(base_path: &Path, match_kind: MatchKind, matcher: Option<globset::GlobMatcher>) -> Vec<MatchEntry> {

    let mut results = Vec::new();
    // walkdir don't async, there is no widely adopted reliable async walkdir in the ecosystem,
    // and you need to pay more attention to async internals and walkdir TOCTOU issues for that,
    // will there really be such infrastructure before ai eliminate related requirements?
    for entry in walkdir::WalkDir::new(base_path)
        .max_depth(10).into_iter()                // arbitrary depth limit
        .filter_entry(|entry| !entry.is_hidden()) // hidden files should be hidden files
        .filter_map(|entry| entry.ok())           // when will this happen?
        .filter(|entry| entry.file_type().is_file())
    {
        let path = entry.path();
        // when will this fail on walkdir iterated path?
        // ignore because single file error should not break search operation
        // follow symlinks here instead of walkdir::follow_links, that does not guard against loops
        let Ok(path) = tokio::fs::canonicalize(path).await else { continue };
        // ignore resolved path outside of search root, get relative path by the way
        let Ok(relative_path) = path.strip_prefix(base_path) else { continue };
        // hardcode ignore target and node_modules
        if relative_path.components().any(|c|
            matches!(c.as_os_str().to_str(), Some("target" | "node_modules"))) { continue }

        if match (&matcher, &match_kind) {
            (None, _) => true,
            (Some(matcher), MatchKind::BaseName) => path.file_name().is_some_and(|name| matcher.is_match(name)),
            (Some(matcher), MatchKind::RelativePath) => matcher.is_match(relative_path),
        } {
            // when will this fail on walkdir iterated path?
            // ignore because single file error should not break glob operation
            let Ok(metadata) = entry.metadata() else { continue };
            // when will mtime become not available? how to deliberately make a system time out of jiff's range?
            // and their answers make the double default to unix epoch here
            let mtime = jiff::Timestamp::try_from(metadata.modified().unwrap_or(std::time::UNIX_EPOCH)).unwrap_or_default();
            // take some time to get metadata of all matched entries, take it and print something from it
            results.push(MatchEntry { path, metadata, mtime });
        }
    }
    // most recently modified first, then path for deterministic results
    results.sort_unstable_by(|m1, m2| m2.mtime.cmp(&m1.mtime).then_with(|| m1.path.cmp(&m2.path)));
    results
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
        description: concat!("Find files, not directories, whose paths match a glob pattern. ",
            "Skips hidden files/directories; returns up to 100 paths with recently modified first."),
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("Search root directory.")),
            ("pattern", JsonSchema::string(concat!("Glob pattern to match file paths against (e.g. \"**/*.ts\", \"src/**/*.test.js\"). ",
                "A pattern with no \"/\" matches the basename at any depth (find -name); include a separator to anchor the depth (find -path). ",
                "Use \"{pattern1,pattern2}\" for alternatives, e.g. \"{*.js,*.ts,*.jsx,*.tsx}\"."))),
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
        let match_kind = if input.pattern.contains('/') { MatchKind::RelativePath } else { MatchKind::BaseName };
        let matcher = globset::GlobBuilder::new(&input.pattern)
            .literal_separator(true) // avoid * and ? matching path separator, why is this default disabled?
            .build().with_context(|| format!("invalid glob pattern {}", input.pattern))?
            .compile_matcher();
        let mut matches = read_dir_recursively(&search_root, match_kind, Some(matcher)).await;

        matches.truncate(100);
        // glob file don't dry, but should display something
        if ctx.dry {
            println!("glob pattern {} in {} get {} results", input.pattern, search_root.display(), matches.len());
        }
        let mut result = String::new();
        result.push_str("---\n");
        writeln!(&mut result, "Glob pattern {} in {} get {} results.", input.pattern, search_root.display(), matches.len())?;
        result.push_str("---\n");
        for r#match in matches {
            writeln!(&mut result, "{}    {}    {:.3}kb", r#match.path.display(),
                r#match.mtime.strftime("%Y-%m-%d %H:%M:%S"), r#match.metadata.len() as f64 / 1024.0)?;
        }
        result.truncate(result.trim_ascii_end().len());
        Ok(Some(ToolRunResult::text(result)))
    }
}

#[derive(Deserialize)]
pub struct GrepFileInput {
    pub pattern: String,
    pub path: Option<String>,
    pub include: Option<String>,
}
pub struct GrepFileTool;
impl Tool for GrepFileTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "grep",
        description: concat!(
            "Search file contents with a regular expression, matched one line at a time. ",
            "Returns matching lines as \"path:line:content\". ",
            "Skips hidden files/directories; returns up to 200 matches.",
        ),
        input_schema: JsonSchema::object(&[
            ("pattern", JsonSchema::string("Regular expression to search for.")),
            ("path", JsonSchema::string("File or directory to search. Defaults to the session workspace; a relative path resolves against it.")),
            ("include", JsonSchema::string(concat!(
                "One glob filter for which files to search (e.g. \"**/*.ts\", \"src/**/*.test.js\"). ",
                "A pattern with no \"/\" matches the basename at any depth (find -name); include a separator to anchor the depth (find -path). ",
                "Use \"{pattern1,pattern2}\" for alternatives, e.g. \"{package.json,src/**.ts,docs}\". "))),
        ], &["pattern"]),
    };
    type Input = GrepFileInput;
    async fn run(ctx: ToolRunContext<'_>, input: GrepFileInput) -> Result<Option<ToolRunResult>> {
        // also see https://www.man7.org/linux/man-pages/man1/grep.1.html
        // if you was reading glob and expecting some specifications for the pattern here, don't forget the "re" in "grep" is regular expression

        if input.pattern.is_empty() {
            bail!("pattern cannot be empty");
        }
        let regex = regex::Regex::new(&input.pattern)
            .with_context(|| format!("invalid regex pattern {}", input.pattern))?;

        let base_path = match input.path.as_deref() {
            Some("") => bail!("path cannot be empty"),
            None => ctx.workspace.to_path_buf(),
            Some(path) => ctx.workspace.join(path),
        };
        let base_path = tokio::fs::canonicalize(&base_path).await
            .with_context(|| format!("failed to resolve path {}", base_path.display()))?;
        let path_metadata = tokio::fs::metadata(&base_path).await
            .with_context(|| format!("failed to stat path {}", base_path.display()))?;

        let mut is_single_file = false;
        let files = if path_metadata.is_file() {
            is_single_file = true;
            vec![base_path.clone()]
        } else if !path_metadata.is_dir() {
            bail!("path {} is neither a regular file nor a directory", base_path.display());
        } else if let Some(path_pattern) = &input.include {
            let match_kind = if path_pattern.contains('/') { MatchKind::RelativePath } else { MatchKind::BaseName };
            let matcher = globset::GlobBuilder::new(path_pattern)
                .literal_separator(true) // avoid * and ? matching path separator
                .build().with_context(|| format!("invalid glob pattern {}", path_pattern))?
                .compile_matcher();
            read_dir_recursively(&base_path, match_kind, Some(matcher)).await.into_iter().map(|e| e.path).collect::<Vec<_>>()
        } else {
            read_dir_recursively(&base_path, MatchKind::BaseName, None).await.into_iter().map(|e| e.path).collect::<Vec<_>>()
        };

        struct MatchEntry { path: PathBuf, location: String, content: String }
        let mut matches = Vec::new();
        let mut is_truncated = false;
        for file_path in &files {
            let original_content = match tokio::fs::read_to_string(file_path).await {
                Ok(content) => content,
                Err(e) if is_single_file => return Err(e)
                    .with_context(|| format!("failed to read file {}", file_path.display())),
                // skip unreadable or non-UTF-8 files during directory/glob search
                Err(_) => continue,
            };
            for (row_index, row) in original_content.lines().enumerate() {
                if row.len() > 200 {
                    if let Some(r#match) = regex.find(row) {
                        let start = row.floor_char_boundary(r#match.start().saturating_sub(100));
                        let end = row.ceil_char_boundary(std::cmp::min(r#match.end() + 100, row.len()));
                        let location = format!("{}:{}", row_index + 1, r#match.start());
                        let match_content = format!("{begin}{main}{end}", main=&row[start..end],
                            begin=if start == 0 { "" } else { "..." }, end=if end == row.len() { "" } else { "..." });
                        matches.push(MatchEntry { path: file_path.clone(), location, content: match_content });
                    }
                } else if regex.is_match(row) {
                    matches.push(MatchEntry { path: file_path.clone(), location: (row_index + 1).to_string(), content: row.to_string() });
                }
            }
            if matches.len() > 200 { is_truncated = true; matches.truncate(200); break; }
        }
        let mut match_paths = matches.iter().map(|m| m.path.as_path()).collect::<Vec<_>>();
        match_paths.sort_unstable();
        match_paths.dedup();

        // grep is read-only, but should display something in dry run
        if ctx.dry {
            println!("grep pattern {} in {} get {} matches in {} files",
                input.pattern, base_path.display(), matches.len(), match_paths.len());
        }

        let mut result = String::new();
        result.push_str("---\n");
        writeln!(&mut result, "Grep pattern {} in {} get {} matches in {} files.",
            input.pattern, base_path.display(), matches.len(), match_paths.len())?;
        if is_truncated {
            result.push_str("Truncate results to 200 matches.\n");
        }
        result.push_str("---\n");
        for r#match in matches {
            writeln!(&mut result, "{}:{}:{}", r#match.path.display(), r#match.location, r#match.content)?;
        }
        /* if some debug flag {
            result.push_str("---\n");
            for file_path in &files { writeln!(&mut result, "{}", file_path.display())?; }
        } */
        result.truncate(result.trim_ascii_end().len());
        Ok(Some(ToolRunResult::text(result)))
    }
}
