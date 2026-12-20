use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use super::schema::*;
use super::fs::*;
use super::shell::*;

// test file system tools and shell tool, web tools cannot unit test

/// Temporary workspace with automatic teardown when the test finishes.
struct TestWorkspace {
    path: PathBuf,
}

impl TestWorkspace {
    fn new(name: &str) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "huan-tools-test-{}-{}-{}",
            std::process::id(),
            id,
            name,
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("failed to create test workspace");
        let path = fs::canonicalize(&path).expect("failed to canonicalize test workspace");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
    fn join(&self, relative: &str) -> PathBuf {
        self.path.join(relative)
    }

    fn ctx(&self) -> ToolRunContext<'_> {
        ToolRunContext { workspace: self.path(), api_key: None, dry: false }
    }
    fn dry_ctx(&self) -> ToolRunContext<'_> {
        ToolRunContext { workspace: self.path(), api_key: None, dry: true }
    }

    fn write(&self, relative: &str, content: &str) {
        let path = self.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("failed to create test file parent");
        }
        fs::write(&path, content).expect("failed to write test file");
    }
    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.join(relative)).expect("failed to read test file")
    }
    fn exists(&self, relative: &str) -> bool {
        self.join(relative).exists()
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.path)
            && e.kind() != ErrorKind::NotFound
        {
            eprintln!("failed to remove test workspace {}: {}", self.path.display(), e);
        }
    }
}

fn expect_value(result: ToolRunResult) -> String {
    result.value.expect("expected tool call to return a value")
}
fn assert_tool_error(result: Result<ToolRunResult>, expected: &str) {
    let actual = result.expect_err("expected tool call to fail").to_string();
    assert_eq!(actual, expected);
}

async fn run_read(
    ctx: ToolRunContext<'_>,
    path: &str,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<ToolRunResult> {
    ReadFileTool::handle(ctx, ReadFileInput {
        path: path.to_string(),
        limit,
        offset,
    }).await
}

async fn run_write(
    ctx: ToolRunContext<'_>,
    path: &str,
    content: &str,
) -> Result<ToolRunResult> {
    WriteFileTool::handle(ctx, WriteFileInput {
        path: path.to_string(),
        content: content.to_string(),
    }).await
}

async fn run_edit(
    ctx: ToolRunContext<'_>,
    path: &str,
    old_content: &str,
    new_content: &str,
) -> Result<ToolRunResult> {
    EditFileTool::handle(ctx, EditFileInput {
        path: path.to_string(),
        old_content: old_content.to_string(),
        new_content: new_content.to_string(),
    }).await
}

async fn run_batch_edit(
    ctx: ToolRunContext<'_>,
    path: &str,
    edits: &[(&str, &str)],
) -> Result<ToolRunResult> {
    let edits = edits.iter()
        .map(|(old, new)| Replacement { old: old.to_string(), new: new.to_string() })
        .collect();
    BatchEditFileTool::handle(ctx, BatchEditFileInput {
        path: path.to_string(),
        edits,
    }).await
}

async fn run_shell(ctx: ToolRunContext<'_>, command: &str) -> Result<ToolRunResult> {
    RunShellTool::handle(ctx, RunShellInput {
        command: command.to_string(),
        description: "test".to_string(),
    }).await
}

// read file

#[tokio::test]
async fn read_file_reads_all_lines() {
    let ws = TestWorkspace::new("read-all");
    ws.write("test.txt", "line 1\nline 2\nline 3\nline 4\nline 5\n");

    let value = expect_value(run_read(ws.ctx(), "test.txt", None, None).await.expect("read should succeed"));
    assert_eq!(
        value,
        format!(
            "---\nRead {} lines 1 to 5, end of file.\n---\nline 1\nline 2\nline 3\nline 4\nline 5",
            ws.join("test.txt").display(),
        ),
    );
}

#[tokio::test]
async fn read_file_respects_limit() {
    let ws = TestWorkspace::new("read-limit");
    ws.write("test.txt", "line 1\nline 2\nline 3\nline 4\nline 5\n");

    let value = expect_value(run_read(ws.ctx(), "test.txt", Some(3), None).await.expect("read should succeed"));
    assert_eq!(
        value,
        format!(
            "---\nRead {} lines 1 to 3, did not reach end of file.\n---\nline 1\nline 2\nline 3",
            ws.join("test.txt").display(),
        ),
    );
}

#[tokio::test]
async fn read_file_respects_offset() {
    let ws = TestWorkspace::new("read-offset");
    ws.write("test.txt", "line 1\nline 2\nline 3\nline 4\nline 5\n");

    let value = expect_value(run_read(ws.ctx(), "test.txt", None, Some(4)).await.expect("read should succeed"));
    assert_eq!(
        value,
        format!(
            "---\nRead {} lines 5 to 5, end of file.\n---\nline 5",
            ws.join("test.txt").display(),
        ),
    );
}

#[tokio::test]
async fn read_file_reports_end_of_file_at_exact_limit() {
    let ws = TestWorkspace::new("read-exact-limit");
    ws.write("test.txt", "line 1\nline 2\nline 3\nline 4\nline 5\n");

    // Reading the last line should report that end of file was reached, even when
    // the line limit is exhausted at the same time.
    let value = expect_value(run_read(ws.ctx(), "test.txt", Some(1), Some(4)).await.expect("read should succeed"));
    assert_eq!(
        value,
        format!(
            "---\nRead {} lines 5 to 5, end of file.\n---\nline 5",
            ws.join("test.txt").display(),
        ),
    );
}

#[tokio::test]
async fn read_file_truncates_content_over_limit() {
    let ws = TestWorkspace::new("read-truncate");
    ws.write("long.txt", &"a".repeat(MAX_CONTENT_BYTES + 1));

    let value = expect_value(run_read(ws.ctx(), "long.txt", None, None).await.expect("read should succeed"));
    let prefix = format!(
        "---\nRead {} lines 1 to 1, end of file.\nTruncate content at 100kb boundary.\n---\n",
        ws.join("long.txt").display(),
    );
    assert!(value.starts_with(&prefix), "unexpected header: {:?}", value.get(..prefix.len()));
    let content = &value[prefix.len()..];
    assert_eq!(content.len(), MAX_CONTENT_BYTES);
    assert!(content.bytes().all(|byte| byte == b'a'));
}

#[tokio::test]
async fn read_file_errors_on_invalid_path() {
    let ws = TestWorkspace::new("read-path-errors");

    assert_tool_error(run_read(ws.ctx(), "", None, None).await, "path cannot be empty");
    assert_tool_error(
        run_read(ws.ctx(), "missing.txt", None, None).await,
        &format!("failed to resolve path {}", ws.join("missing.txt").display()),
    );

    fs::create_dir(ws.join("dir")).expect("failed to create test directory");
    assert_tool_error(
        run_read(ws.ctx(), "dir", None, None).await,
        &format!("{} is not a regular file", ws.join("dir").display()),
    );

    let outside = TestWorkspace::new("read-outside");
    outside.write("secret.txt", "secret");
    let outside_path = outside.join("secret.txt");
    let outside_path = outside_path.to_str().expect("test path should be valid utf8");
    assert_tool_error(
        run_read(ws.ctx(), outside_path, None, None).await,
        "cannot read file out of workspace",
    );
}

#[tokio::test]
async fn read_file_errors_on_invalid_range() {
    let ws = TestWorkspace::new("read-range-errors");
    ws.write("test.txt", "line 1\nline 2\nline 3\n");

    assert_tool_error(run_read(ws.ctx(), "test.txt", Some(0), None).await, "limit 0 out of range");
    assert_tool_error(run_read(ws.ctx(), "test.txt", None, Some(10)).await, "offset 10 out of range");
}

// write file

#[tokio::test]
async fn write_file_creates_file_and_parent_directories() {
    let ws = TestWorkspace::new("write-create");

    let value = expect_value(run_write(ws.ctx(), "new.txt", "hello\nworld\n").await.expect("write should succeed"));
    assert_eq!(
        value,
        format!("Write to {} with 12 bytes of content.", ws.join("new.txt").display()),
    );
    assert_eq!(ws.read("new.txt"), "hello\nworld\n");

    let value = expect_value(run_write(ws.ctx(), "sub/other.txt", "abc").await.expect("write should succeed"));
    assert_eq!(
        value,
        format!("Write to {} with 3 bytes of content.", ws.join("sub/other.txt").display()),
    );
    assert_eq!(ws.read("sub/other.txt"), "abc");
}

#[tokio::test]
async fn write_file_overwrites_existing_file() {
    let ws = TestWorkspace::new("write-overwrite");
    ws.write("existing.txt", "old content that is longer");

    let value = expect_value(run_write(ws.ctx(), "existing.txt", "new").await.expect("write should succeed"));
    assert_eq!(
        value,
        format!("Write to {} with 3 bytes of content.", ws.join("existing.txt").display()),
    );
    assert_eq!(ws.read("existing.txt"), "new");
}

#[tokio::test]
async fn write_file_dry_run_does_not_write() {
    let ws = TestWorkspace::new("write-dry-run");

    let result = run_write(ws.dry_ctx(), "dry.txt", "content").await.expect("dry run should succeed");
    assert!(result.value.is_none());
    assert!(result.metadata.is_empty());
    assert!(!ws.exists("dry.txt"));
}

#[tokio::test]
async fn write_file_errors_on_invalid_path() {
    let ws = TestWorkspace::new("write-path-errors");

    assert_tool_error(run_write(ws.ctx(), "", "x").await, "path cannot be empty");
    assert_tool_error(
        run_write(ws.ctx(), "../escape.txt", "x").await,
        "not allow parent path component '..' in provided path",
    );

    let outside = TestWorkspace::new("write-outside");
    let outside_path = outside.join("escape.txt");
    let outside_path = outside_path.to_str().expect("test path should be valid utf8");
    assert_tool_error(
        run_write(ws.ctx(), outside_path, "x").await,
        "cannot write file out of workspace",
    );
}

#[tokio::test]
async fn write_file_errors_on_oversized_content() {
    let ws = TestWorkspace::new("write-content-errors");
    let content = "x".repeat(MAX_CONTENT_BYTES + 1);

    assert_tool_error(
        run_write(ws.ctx(), "big.txt", &content).await,
        "content size exceeds limit 100kb",
    );
    assert!(!ws.exists("big.txt"));
}

// single edit file

#[tokio::test]
async fn edit_file_replaces_unique_content() {
    let ws = TestWorkspace::new("edit-replace");
    ws.write("edit.txt", "apple\nbanana\ncherry\n");

    let value = expect_value(run_edit(ws.ctx(), "edit.txt", "banana", "kiwi").await.expect("edit should succeed"));
    assert_eq!(
        value,
        format!(
            "Edit {} replace 6 bytes of content with 4 bytes of content.",
            ws.join("edit.txt").display(),
        ),
    );
    assert_eq!(ws.read("edit.txt"), "apple\nkiwi\ncherry\n");
}

#[tokio::test]
async fn edit_file_dry_run_does_not_modify_file() {
    let ws = TestWorkspace::new("edit-dry-run");
    ws.write("edit.txt", "apple\nbanana\ncherry\n");

    let result = run_edit(ws.dry_ctx(), "edit.txt", "banana", "durian").await.expect("dry run should succeed");
    assert!(result.value.is_none());
    assert_eq!(ws.read("edit.txt"), "apple\nbanana\ncherry\n");
}

#[tokio::test]
async fn edit_file_errors_on_invalid_path() {
    let ws = TestWorkspace::new("edit-path-errors");

    assert_tool_error(run_edit(ws.ctx(), "", "a", "b").await, "path cannot be empty");
    assert_tool_error(
        run_edit(ws.ctx(), "missing.txt", "a", "b").await,
        &format!("failed to resolve path {}", ws.join("missing.txt").display()),
    );

    fs::create_dir(ws.join("dir")).expect("failed to create test directory");
    assert_tool_error(
        run_edit(ws.ctx(), "dir", "a", "b").await,
        &format!("{} is not a regular file", ws.join("dir").display()),
    );

    let outside = TestWorkspace::new("edit-outside");
    outside.write("secret.txt", "secret");
    let outside_path = outside.join("secret.txt");
    let outside_path = outside_path.to_str().expect("test path should be valid utf8");
    assert_tool_error(
        run_edit(ws.ctx(), outside_path, "secret", "x").await,
        "cannot read file out of workspace",
    );
}

#[tokio::test]
async fn edit_file_errors_on_invalid_content() {
    let ws = TestWorkspace::new("edit-content-errors");
    ws.write("edit.txt", "apple\nbanana\ncherry\n");
    let long_content = "x".repeat(MAX_CONTENT_BYTES + 1);

    assert_tool_error(run_edit(ws.ctx(), "edit.txt", "", "x").await, "old-content cannot be empty");
    assert_tool_error(run_edit(ws.ctx(), "edit.txt", "banana", "").await, "new-content cannot be empty");
    assert_tool_error(
        run_edit(ws.ctx(), "edit.txt", &long_content, "x").await,
        "old-content too long, how do you construct such length in a tool call?",
    );
    assert_tool_error(
        run_edit(ws.ctx(), "edit.txt", "banana", &long_content).await,
        "new-content too long, how do you construct such length in a tool call?",
    );
}

#[tokio::test]
async fn edit_file_errors_on_match_problems() {
    let ws = TestWorkspace::new("edit-match-errors");
    ws.write("edit.txt", "apple\nbanana\ncherry\n");

    assert_tool_error(
        run_edit(ws.ctx(), "edit.txt", "missing", "x").await,
        &format!(
            "provided old-content not found in current content of file {}",
            ws.join("edit.txt").display(),
        ),
    );

    ws.write("dup.txt", "a\nb\na\n");
    assert_tool_error(
        run_edit(ws.ctx(), "dup.txt", "a", "x").await,
        &format!(
            "provided old-content appear multiple times in current content of file {}",
            ws.join("dup.txt").display(),
        ),
    );
}

// batch edit file

#[tokio::test]
async fn batch_edit_file_applies_non_overlapping_edits() {
    let ws = TestWorkspace::new("batch-edit");
    ws.write("batch.txt", "apple\nbanana\ncherry\n");

    let value = expect_value(
        run_batch_edit(ws.ctx(), "batch.txt", &[("apple", "apricot"), ("cherry", "cranberry")])
            .await
            .expect("batch edit should succeed"),
    );
    assert_eq!(
        value,
        format!("Edit {} replace 2 batches of content.", ws.join("batch.txt").display()),
    );
    assert_eq!(ws.read("batch.txt"), "apricot\nbanana\ncranberry\n");
}

#[tokio::test]
async fn batch_edit_file_handles_unsorted_edits() {
    let ws = TestWorkspace::new("batch-edit-unsorted");
    ws.write("batch.txt", "a\nb\n");

    let value = expect_value(
        run_batch_edit(ws.ctx(), "batch.txt", &[("b", "c"), ("a", "d")])
            .await
            .expect("batch edit should succeed"),
    );
    assert_eq!(
        value,
        format!("Edit {} replace 2 batches of content.", ws.join("batch.txt").display()),
    );
    assert_eq!(ws.read("batch.txt"), "d\nc\n");
}

#[tokio::test]
async fn batch_edit_file_dry_run_does_not_modify_file() {
    let ws = TestWorkspace::new("batch-edit-dry-run");
    ws.write("batch.txt", "apple\nbanana\ncherry\n");

    let result = run_batch_edit(ws.dry_ctx(), "batch.txt", &[("apple", "apricot")])
        .await
        .expect("dry run should succeed");
    assert!(result.value.is_none());
    assert_eq!(ws.read("batch.txt"), "apple\nbanana\ncherry\n");
}

#[tokio::test]
async fn batch_edit_file_errors_on_invalid_path() {
    let ws = TestWorkspace::new("batch-edit-path-errors");

    assert_tool_error(run_batch_edit(ws.ctx(), "", &[("a", "b")]).await, "path cannot be empty");
    assert_tool_error(
        run_batch_edit(ws.ctx(), "missing.txt", &[("a", "b")]).await,
        &format!("failed to resolve path {}", ws.join("missing.txt").display()),
    );

    fs::create_dir(ws.join("dir")).expect("failed to create test directory");
    assert_tool_error(
        run_batch_edit(ws.ctx(), "dir", &[("a", "b")]).await,
        &format!("{} is not a regular file", ws.join("dir").display()),
    );

    let outside = TestWorkspace::new("batch-edit-outside");
    outside.write("secret.txt", "secret");
    let outside_path = outside.join("secret.txt");
    let outside_path = outside_path.to_str().expect("test path should be valid utf8");
    assert_tool_error(
        run_batch_edit(ws.ctx(), outside_path, &[("secret", "x")]).await,
        "cannot read file out of workspace",
    );
}

#[tokio::test]
async fn batch_edit_file_errors_on_invalid_edits() {
    let ws = TestWorkspace::new("batch-edit-content-errors");
    ws.write("batch.txt", "a\nb\n");
    let long_content = "x".repeat(MAX_CONTENT_BYTES + 1);

    assert_tool_error(
        run_batch_edit(ws.ctx(), "batch.txt", &[("", "x")]).await,
        "edits[0].old cannot be empty",
    );
    assert_tool_error(
        run_batch_edit(ws.ctx(), "batch.txt", &[("a", "")]).await,
        "edits[0].new cannot be empty",
    );
    assert_tool_error(
        run_batch_edit(ws.ctx(), "batch.txt", &[(&long_content, "x")]).await,
        "original text too long, how do you construct such length in a tool call?",
    );
    assert_tool_error(
        run_batch_edit(ws.ctx(), "batch.txt", &[("a", &long_content)]).await,
        "replacement text too long, how do you construct such length in a tool call?",
    );
}

#[tokio::test]
async fn batch_edit_file_errors_on_match_and_overlap_problems() {
    let ws = TestWorkspace::new("batch-edit-match-errors");
    ws.write("batch.txt", "apple\nbanana\ncherry\n");

    assert_tool_error(
        run_batch_edit(ws.ctx(), "batch.txt", &[("apple", "x"), ("missing", "y")]).await,
        &format!(
            "edits[1].old not found in current content of file {}",
            ws.join("batch.txt").display(),
        ),
    );

    ws.write("dup.txt", "z\nz\n");
    assert_tool_error(
        run_batch_edit(ws.ctx(), "dup.txt", &[("z", "y")]).await,
        &format!(
            "edits[0].old appear multiple times in current content of file {}",
            ws.join("dup.txt").display(),
        ),
    );

    ws.write("overlap.txt", "d\nc\n");
    assert_tool_error(
        run_batch_edit(ws.ctx(), "overlap.txt", &[("d\nc\n", "e"), ("c", "f")]).await,
        &format!(
            "edits overlap in current content of file {}, merge overlapping edits into one",
            ws.join("overlap.txt").display(),
        ),
    );
}

// run shell command

#[tokio::test]
async fn run_shell_captures_stdout() {
    let ws = TestWorkspace::new("shell-stdout");

    let value = expect_value(run_shell(ws.ctx(), "echo hello").await.expect("shell should run"));
    assert_eq!(
        value,
        "---\nRun command completed with exit status: 0, stdout 6 bytes of content\n---\nhello",
    );
}

#[tokio::test]
async fn run_shell_captures_stderr() {
    let ws = TestWorkspace::new("shell-stderr");

    let value = expect_value(run_shell(ws.ctx(), "echo warn >&2").await.expect("shell should run"));
    assert_eq!(
        value,
        concat!(
            "---\nRun command completed with exit status: 0, stdout 0 bytes of content, ",
            "stderr 5 bytes of content\n---\n------\nSTDERR\n------\nwarn",
        ),
    );
}

#[tokio::test]
async fn run_shell_captures_both_stdout_and_stderr() {
    let ws = TestWorkspace::new("shell-both");

    let value = expect_value(run_shell(ws.ctx(), "echo out; echo err >&2").await.expect("shell should run"));
    assert_eq!(
        value,
        concat!(
            "---\nRun command completed with exit status: 0, stdout 4 bytes of content, ",
            "stderr 4 bytes of content\n---\nout\n------\nSTDERR\n------\nerr",
        ),
    );
}

#[tokio::test]
async fn run_shell_reports_nonzero_exit_status() {
    let ws = TestWorkspace::new("shell-nonzero");

    let value = expect_value(run_shell(ws.ctx(), "false").await.expect("shell should run"));
    assert_eq!(
        value,
        "---\nRun command completed with exit status: 1, stdout 0 bytes of content\n---",
    );
}

#[tokio::test]
async fn run_shell_runs_in_workspace_directory() {
    let ws = TestWorkspace::new("shell-cwd");
    let workspace = ws.path().display().to_string();

    let value = expect_value(run_shell(ws.ctx(), "pwd").await.expect("shell should run"));
    assert_eq!(
        value,
        format!(
            "---\nRun command completed with exit status: 0, stdout {} bytes of content\n---\n{}",
            workspace.len() + 1,
            workspace,
        ),
    );
}

#[tokio::test]
async fn run_shell_dry_run_does_not_execute_command() {
    let ws = TestWorkspace::new("shell-dry-run");

    let result = run_shell(ws.dry_ctx(), "touch created.txt").await.expect("dry run should succeed");
    assert!(result.value.is_none());
    assert!(result.metadata.is_empty());
    assert!(!ws.exists("created.txt"));
}
