use std::fmt::Write as _;
use std::fs;
use std::io::{Read as _, Write as _, BufRead as _, BufReader};
use anyhow::{bail, Result, Context as _};
use serde::Deserialize;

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

    const NAME: &str = "read";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Read contents of a file. Use limit and offset to restrict read range, default to read beginning 1000 lines of content.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to read.")),
            ("limit", JsonSchema::number("Lines to read from the file.")),
            ("offset", JsonSchema::number("Beinning lines to skip.")),
        ], &["path"]),
    };

    type Input = ReadFileInput;
    // TODO change fs operations to async
    async fn run(ctx: ToolRunContext<'_>, input: ReadFileInput) -> Result<ToolRunResult> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // canonicalize ., .. and symlinks, checks file exist by the way
        let file_path = fs::canonicalize(&file_path)
            .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
        if !file_path.starts_with(&ctx.workspace) {
            bail!("cannot read file out of workspace");
        }
        let file_metadata = fs::metadata(&file_path)
            .with_context(|| format!("failed to stat file {}", file_path.display()))?;
        if !file_metadata.is_file() {
            bail!("{} is not a regular file", file_path.display())
        }

        let offset = input.offset.unwrap_or(0);
        let limit = input.limit.unwrap_or(1000);
        if limit == 0 {
            bail!("limit {} out of range", limit);
        }

        let file = fs::File::open(&file_path)
            .with_context(|| format!("failed to open file {}", file_path.display()))?;
        let mut reader = BufReader::new(file);

        let mut skipped_lines = 0;
        // use this capacity assume text files normally wrap before screen width
        let mut skipped_buffer = String::with_capacity(200);
        while skipped_lines < offset {
            skipped_buffer.clear();
            match reader.read_line(&mut skipped_buffer) {
                // offset out of range
                Ok(0) => return Ok(ToolRunResult::from_value(format!(
                    "---\nRead {} out of range, file contains {} lines of content.\n---",
                    file_path.display(), skipped_lines))),
                Ok(_) => skipped_lines += 1,
                // this may happen when e.g. invalid utf8
                Err(e) => bail!("failed to read file {}: {}", file_path.display(), e),
            }
        }

        let mut read_lines = 0;
        let mut read_result = String::new();
        let mut read_to_end = false;
        for _ in 0..limit {
            match reader.read_line(&mut read_result) {
                Err(e) => bail!("failed to read file {}: {}", file_path.display(), e),
                Ok(0) => { read_to_end = true; break; },
                Ok(_) => { read_lines += 1; if read_result.len() > MAX_CONTENT_BYTES { break; } },
            }
        }

        // if it exactly read last line, should report as reach end of file
        // I guess this may be encountered when ai run some commands to get line count and read exactly to end
        if !read_to_end {
            let mut remaining_buffer = [0];
            match reader.read(&mut remaining_buffer) {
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

        Ok(ToolRunResult::from_value(format!("{}{}", front_matter, read_result.trim_ascii())))
        // read file don't dry if you have searched for it until here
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

    const NAME: &str = "write";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Write contents to a file. The file is created if not exist, truncated if already exist, parent directories are created if not exist.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to write.")),
            ("content", JsonSchema::string("The content to write.")),
        ], &["path", "content"]),
    };

    type Input = WriteFileInput;
    // TODO change fs operations to async
    async fn run(ctx: ToolRunContext<'_>, input: WriteFileInput) -> Result<ToolRunResult> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // std::fs::canonicalize do not work on file not exist
        // std::path::absolute do not work with .. in posix systems,
        // the correct answer is directly reject ..
        if file_path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            bail!("not allow parent path component '..' in provided path");
        } else if !file_path.starts_with(&ctx.workspace) {
            bail!("cannot write file out of workspace");
        }
        if let Some(parent_path) = file_path.parent() {
            fs::create_dir_all(parent_path).with_context(||
                format!("failed to create parent directory {}", parent_path.display()))?;
        }

        if input.content.len() > MAX_CONTENT_BYTES {
            bail!("content size exceeds limit 100kb");
        }

        if ctx.dry {
            println!("will write file {}\n{}", file_path.display(), input.content);
            return Ok(ToolRunResult::dry());
        }
        let mut file = fs::File::create(&file_path)?;
        file.write_all(input.content.as_bytes())
            .with_context(|| format!("failed to write file {}", file_path.display()))?;
        // canonicalize after write
        let result_file_path = fs::canonicalize(&file_path)
            .with_context(|| format!("failed to resolve path {} after write", file_path.display()))?;
        if !result_file_path.starts_with(&ctx.workspace) {
            bail!("how do you achieve this?"); // by TOCTOU, create symlink after validation before write
        }

        Ok(ToolRunResult::from_value(format!("Write to {} with {} bytes of content.", result_file_path.display(), input.content.len())))
    }
}

// edit file replace content in an existing file
#[derive(Deserialize)]
pub struct EditFileInput {
    pub path: String,
    #[serde(alias = "old-content", alias = "oldContent")]
    pub old_content: String,
    #[serde(alias = "new-content", alias = "newContent")]
    pub new_content: String,
}
pub struct EditFileTool;
impl Tool for EditFileTool {

    const NAME: &str = "single-edit";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Replace content in a file.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to edit.")),
            ("old-content", JsonSchema::string("The exact content to replace.")),
            ("new-content", JsonSchema::string("The content to write.")),
            // oh, forget to change this
        ], &["path", "old-content", "new-content"]),
    };

    type Input = EditFileInput;
    // TODO change fs operations to async
    async fn run(ctx: ToolRunContext<'_>, input: EditFileInput) -> Result<ToolRunResult> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // canonicalize ., .. and symlinks, checks file exist by the way
        let file_path = fs::canonicalize(&file_path)
            .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
        if !file_path.starts_with(&ctx.workspace) {
            bail!("cannot read file out of workspace");
        }
        let file_metadata = fs::metadata(&file_path)
            .with_context(|| format!("failed to stat file {}", file_path.display()))?;
        if !file_metadata.is_file() {
            bail!("{} is not a regular file", file_path.display())
        }

        if input.old_content.is_empty() {
            bail!("old-content cannot be empty");
        } else if input.old_content.len() > MAX_CONTENT_BYTES {
            bail!("old-content too long, how do you construct such length in a tool call?");
        } else if input.new_content.is_empty() {
            bail!("new-content cannot be empty");
        } else if input.new_content.len() > MAX_CONTENT_BYTES {
            bail!("new-content too long, how do you construct such length in a tool call?");
        }

        // you can in theory work with file object when old content and new content have same length
        // but that's too rare I guess, so normally you always need to read all
        let original_content = fs::read_to_string(&file_path)
            .with_context(|| format!("failed to read file {}", file_path.display()))?;
        let Some(first_position) = original_content.find(&input.old_content) else {
            bail!("provided old-content not found in original content of file {}", file_path.display());
        };
        // unwrap:
        // returned first_position is at code point boundary, and the following content
        // is exactly same as old-content, so add them still result in a code point boundary
        if original_content[first_position + input.old_content.len()..].find(&input.old_content).is_some() {
            bail!("provided old-content appear multiple times in original content of file {}", file_path.display());
        }

        let mut new_content = original_content[..first_position].to_string();
        new_content.push_str(&input.new_content);
        new_content.push_str(&original_content[first_position + input.old_content.len()..]);

        if ctx.dry {
            println!("will edit file {path}\n{old}{sep}{new}",
                sep="---------------\nOLD ^^^ vvv NEW\n---------------\n",
                path=file_path.display(), old=input.old_content, new=input.new_content);
            return Ok(ToolRunResult::dry())
        }
        fs::write(&file_path, &new_content)
            .with_context(|| format!("failed to write file {}", file_path.display()))?;
        Ok(ToolRunResult::from_value(format!(
            "Edit {} replace {} bytes of content with {} bytes of content.",
            file_path.display(), input.old_content.len(), input.new_content.len())))
    }
}

// edit file replace content in an existing file
// TODO if this work good, replace the single edit tool
#[derive(Deserialize)]
pub struct Replacement {
    pub old: String,
    pub new: String,
}
#[derive(Deserialize)]
pub struct BatchEditFileInput {
    pub path: String,
    pub edits: Vec<Replacement>,
}
pub struct BatchEditFileTool;
impl Tool for BatchEditFileTool {

    const NAME: &str = "edit";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: concat!(
            "Edit a single file using exact text replacement. Every edits[].old must match a unique, non-overlapping region of the original file.",
            "If two changes affect the same block or nearby lines, merge them into one edit instead of emitting overlapping edits. Do not include large unchanged regions just to connect distant changes.",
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

    type Input = BatchEditFileInput;
    // TODO change fs operations to async
    async fn run(ctx: ToolRunContext<'_>, input: BatchEditFileInput) -> Result<ToolRunResult> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        } else if input.edits.is_empty() {
            bail!("edits cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // canonicalize ., .. and symlinks, checks file exist by the way
        let file_path = fs::canonicalize(&file_path)
            .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
        if !file_path.starts_with(&ctx.workspace) {
            bail!("cannot edit file out of workspace");
        }
        let file_metadata = fs::metadata(&file_path)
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

        let original_content = fs::read_to_string(&file_path)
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
            return Ok(ToolRunResult::dry());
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

        fs::write(&file_path, &new_content)
            .with_context(|| format!("failed to write file {}", file_path.display()))?;
        Ok(ToolRunResult::from_value(format!("Edit {} replace {} batches of content.", file_path.display(), input.edits.len())))
    }
}
