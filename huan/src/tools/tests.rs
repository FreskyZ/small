use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use crate::session::ToolResultContentBlock;
use super::*;
use super::fs::*;
use super::shell::*;

struct TestWorkspace {
    path: PathBuf,
    drop: bool,
}

impl TestWorkspace {
    fn new(name: &str) -> Self {
        Self::new_with(name, true)
    }
    // set drop to false to check files for debug
    fn new_with(name: &str, drop: bool) -> Self {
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
        Self { path, drop }
    }
    fn join(&self, relative: &str) -> PathBuf {
        self.path.join(relative)
    }

    fn ctx(&self) -> ToolRunContext<'_> {
        ToolRunContext { workspace: &self.path, api_key: None, dry: false }
    }
    fn dry_ctx(&self) -> ToolRunContext<'_> {
        ToolRunContext { workspace: &self.path, api_key: None, dry: true }
    }

    fn write(&self, relative: &str, content: &str) {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("failed to create test file parent");
        }
        fs::write(&path, content).expect("failed to write test file");
    }
    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.path.join(relative)).expect("failed to read test file")
    }
    fn exists(&self, relative: &str) -> bool {
        self.path.join(relative).exists()
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        if self.drop {
            if let Err(e) = fs::remove_dir_all(&self.path)
                && e.kind() != ErrorKind::NotFound
            {
                eprintln!("failed to remove test workspace {}: {}", self.path.display(), e);
            }
        }
    }
}

#[tokio::test]
async fn read_file() {

    macro_rules! case {
        ($workspace:expr, expect read($path:expr) to be $expect:expr) => {{
            let result = ReadFileTool::run(
                $workspace.ctx(),
                ReadFileInput{ path: $path.to_string(), limit: None, offset: None },
            ).await.expect("unexpected error").expect("not dry");
            assert_eq!(result.content.len(), 1);
            let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
            assert_eq!(*value, $expect);
        }};
        ($workspace:expr, expect read($path:expr, $limit:expr, $offset:expr) to be $expect:expr) => {{
            let result = ReadFileTool::run(
                $workspace.ctx(),
                ReadFileInput{ path: $path.to_string(), limit: $limit, offset: $offset },
            ).await.expect("unexpected error").expect("not dry");
            assert_eq!(result.content.len(), 1);
            let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
            assert_eq!(*value, $expect);
        }};
        ($workspace:expr, expect read($path:expr, $limit:expr, $offset:expr) to error $expect:expr) => {{
            let result = ReadFileTool::run(
                $workspace.ctx(),
                ReadFileInput{ path: $path.to_string(), limit: $limit, offset: $offset },
            ).await.expect_err("unexpected not error").to_string();
            assert_eq!(result, $expect);
        }};
    }

    let workspace = TestWorkspace::new("read-file");
    workspace.write("normal.txt", "line 1\nline 2\nline 3\nline 4\nline 5\n");
    workspace.write("empty.txt", "");

    // normal read
    case!(workspace, expect read("normal.txt") to be
        format!("---\nRead {} lines 1 to 5, end of file.\n---\nline 1\nline 2\nline 3\nline 4\nline 5", workspace.join("normal.txt").display()));
    // empty file
    case!(workspace, expect read("empty.txt") to be format!("---\nRead {}, file is empty.\n---", workspace.join("empty.txt").display()));

    // empty path
    case!(workspace, expect read("", None, None) to error "path cannot be empty");
    // not exist file
    case!(workspace, expect read("not-exist.txt", None, None) to error format!("failed to resolve path {}", workspace.join("not-exist.txt").display()));
    // not regular file
    fs::create_dir(workspace.join("dir")).expect("failed to create test directory?");
    // TODO this error message is not written in my code
    case!(workspace, expect read("dir", None, None) to error format!("{} is not a regular file", workspace.join("dir").display()));
    // read outside workspace
    let workspace2 = TestWorkspace::new("read-file-outside");
    workspace2.write("secret.txt", "secret");
    let workspace2_path = workspace2.join("secret.txt");
    let workspace2_path = workspace2_path.to_str().expect("failed to tostr a test path?");
    case!(workspace, expect read(workspace2_path, None, None) to error "cannot read file out of workspace");

    // limit and offset
    case!(workspace, expect read("normal.txt", Some(0), None) to error "limit 0 out of range");
    case!(workspace, expect read("normal.txt", Some(3), None) to be
        format!("---\nRead {} lines 1 to 3, did not reach end of file.\n---\nline 1\nline 2\nline 3", workspace.join("normal.txt").display()));
    case!(workspace, expect read("normal.txt", None, Some(4)) to be
        format!("---\nRead {} lines 5 to 5, end of file.\n---\nline 5", workspace.join("normal.txt").display()));
    case!(workspace, expect read("normal.txt", Some(3), Some(1)) to be
        format!("---\nRead {} lines 2 to 4, did not reach end of file.\n---\nline 2\nline 3\nline 4", workspace.join("normal.txt").display()));

    // limit overflow result in normal read to end
    case!(workspace, expect read("normal.txt", Some(100), None) to be
        format!("---\nRead {} lines 1 to 5, end of file.\n---\nline 1\nline 2\nline 3\nline 4\nline 5", workspace.join("normal.txt").display()));
    // offset overflow result in read nothing
    case!(workspace, expect read("normal.txt", None, Some(10)) to be
        format!("---\nRead {} out of range, file contains 5 lines of content.\n---", workspace.join("normal.txt").display()));

    // limit + offset = exact length should return eof
    case!(workspace, expect read("normal.txt", Some(1), Some(4)) to be
        format!("---\nRead {} lines 5 to 5, end of file.\n---\nline 5", workspace.join("normal.txt").display()));

    // don't really create a arbitrarily large file to test arbitrary truncate at arbirarily large boundary in a unit test
}

#[tokio::test]
async fn write_file() {

    macro_rules! case {
        ($workspace:expr, expect write($path:expr, $content:expr) to be $expect:expr) => {{
            let result = WriteFileTool::run(
                $workspace.ctx(),
                WriteFileInput{ path: $path.to_string(), content: $content.to_string() },
            ).await.expect("unexpected error").expect("not dry");
            assert_eq!(result.content.len(), 1);
            let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
            assert_eq!(*value, $expect);
        }};
        ($workspace:expr, expect write($path:expr, $content:expr) to error $expect:expr) => {{
            let result = WriteFileTool::run(
                $workspace.ctx(),
                WriteFileInput{ path: $path.to_string(), content: $content.to_string() },
            ).await.expect_err("unexpected not error").to_string();
            assert_eq!(result, $expect);
        }};
        ($workspace:expr, expect dry write($path:expr, $content:expr) to be noop) => {{
            let result = WriteFileTool::run(
                $workspace.dry_ctx(),
                WriteFileInput{ path: $path.to_string(), content: $content.to_string() },
            ).await.expect("unexpected error");
            assert!(result.is_none());
        }};
    }

    let workspace = TestWorkspace::new("write-file");

    // normal write
    case!(workspace, expect write("new.txt", "hello\nworld\n") to be
        format!("Write to {} with 12 bytes of content.", workspace.join("new.txt").display()));
    assert_eq!(workspace.read("new.txt"), "hello\nworld\n");

    // write to sub path
    case!(workspace, expect write("path/to/file.txt", "hello\nworld2\n") to be
        format!("Write to {} with 13 bytes of content.", workspace.join("path/to/file.txt").display()));
    assert_eq!(workspace.read("path/to/file.txt"), "hello\nworld2\n");

    // overwrite
    workspace.write("existing.txt", "old content that is longer");
    case!(workspace, expect write("existing.txt", "new content") to be
        format!("Write to {} with 11 bytes of content.", workspace.join("existing.txt").display()));
    assert_eq!(workspace.read("existing.txt"), "new content");

    // empty path
    case!(workspace, expect write("", "content") to error "path cannot be empty");
    // .. path, don't write a real important path in this source code, or else stupid static scan will report
    case!(workspace, expect write("../escaped.txt", "content") to error "not allow parent path component '..' in provided path");
    // this writes?
    // case!(workspace, expect write("..\\escaped.txt", "content") to error "not allow parent path component '..' in provided path");
    case!(workspace, expect write("./../.../..../...../.......", "content") to error "not allow parent path component '..' in provided path");

    // write outside workspace
    let workspace2 = TestWorkspace::new("write-file-outside");
    workspace2.write("secret.txt", "secret");
    let workspace2_path = workspace2.join("secret.txt");
    let workspace2_path = workspace2_path.to_str().expect("failed to tostr a test path?");
    case!(workspace, expect write(workspace2_path, "content") to error "cannot write file out of workspace");

    // dry run
    case!(workspace, expect dry write("dry.txt", "content") to be noop);
    assert!(!workspace.exists("dry.txt"));

    // but you can create an arbitrarily long string in memory and not really write that to file
    let content = "x".repeat(MAX_CONTENT_BYTES + 1);
    case!(workspace, expect write("big.txt", content) to error "content size exceeds limit 100kb");
}

#[tokio::test]
async fn edit_file() {

    macro_rules! case {
        ($workspace:expr, expect edit($path:expr, $edits:expr) to be $expect:expr) => {{
            let result = EditFileTool::run(
                $workspace.ctx(),
                EditFileInput{ path: $path.to_string(), edits: $edits.iter()
                    .map(|(old, new)| Replacement { old: old.to_string(), new: new.to_string() }).collect() },
            ).await.expect("unexpected error").expect("not dry");
            assert_eq!(result.content.len(), 1);
            let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
            assert_eq!(*value, $expect);
        }};
        ($workspace:expr, expect edit($path:expr, $edits:expr) to error $expect:expr) => {{
            let result = EditFileTool::run(
                $workspace.ctx(),
                EditFileInput{ path: $path.to_string(), edits: $edits.iter()
                    .map(|(old, new)| Replacement { old: old.to_string(), new: new.to_string() }).collect() },
            ).await.expect_err("unexpected not error").to_string();
            assert_eq!(result, $expect);
        }};
        ($workspace:expr, expect dry edit($path:expr, $edits:expr) to be noop) => {{
            let result = EditFileTool::run(
                $workspace.dry_ctx(),
                EditFileInput{ path: $path.to_string(), edits: $edits.iter()
                    .map(|(old, new)| Replacement { old: old.to_string(), new: new.to_string() }).collect() },
            ).await.expect("unexpected error");
            assert!(result.is_none());
        }};
    }

    let workspace = TestWorkspace::new("edit-file");

    // normal edit
    workspace.write("target1.txt", "apple\nbanana\ncherry\n");
    case!(workspace, expect edit("target1.txt", &[("apple", "apricot"), ("cherry", "cranberry")]) to be
        format!("Edit {} replace 2 batches of content.", workspace.join("target1.txt").display()));
    assert_eq!(workspace.read("target1.txt"), "apricot\nbanana\ncranberry\n");

    // unsorted edit
    workspace.write("target2.txt", "apple\nbanana\ncherry\n");
    case!(workspace, expect edit("target2.txt", &[("cherry", "cranberry"), ("apple", "apricot")]) to be
        format!("Edit {} replace 2 batches of content.", workspace.join("target2.txt").display()));
    assert_eq!(workspace.read("target2.txt"), "apricot\nbanana\ncranberry\n");

    // not found
    workspace.write("target5.txt", "apple\nbanana\ncherry\n");
    case!(workspace, expect edit("target5.txt", &[("apple", "apricot"), ("not-exist", "cranberry")]) to error
        format!("edits[1].old not found in original content of file {}", workspace.join("target5.txt").display()));
    // multiple occurance
    workspace.write("target6.txt", "apple\napplekation\nbadapple\n");
    case!(workspace, expect edit("target6.txt", &[("apple", "apricot"), ("cherry", "cranberry")]) to error
        format!("edits[0].old appear multiple times in original content of file {}", workspace.join("target6.txt").display()));
    // overlaped occurance
    workspace.write("target7.txt", "abrownfoxjumpsoverthelazydog");
    case!(workspace, expect edit("target7.txt",
        &[("abrownfoxjump", "a brown fox don't jump"), ("jumpsoverthelazydog", "jumps into the lazy dog")]) to error
        format!("edits overlap in original content of file {}, merge overlapping edits into one", workspace.join("target7.txt").display()));

    // empty path
    case!(workspace, expect edit("", &[("any", "any")]) to error "path cannot be empty");
    let empty_edits: &[(&str, &str)] = &[];
    case!(workspace, expect edit("any.txt", empty_edits) to error "edits cannot be empty");
    // not exist path
    case!(workspace, expect edit("not-exist.txt", &[("any", "any")]) to error
        format!("failed to resolve path {}", workspace.join("not-exist.txt").display()));
    // not regular file
    fs::create_dir(workspace.join("dir")).expect("failed to create test directory?");
    // TODO this error message is not written in my code
    case!(workspace, expect edit("dir", &[("any", "any")]) to error format!("{} is not a regular file", workspace.join("dir").display()));
    // edit outside workspace
    let workspace2 = TestWorkspace::new("edit-file-outside");
    workspace2.write("secret.txt", "secret");
    let workspace2_path = workspace2.join("secret.txt");
    let workspace2_path = workspace2_path.to_str().expect("failed to tostr a test path?");
    case!(workspace, expect edit(workspace2_path, &[("any", "any")]) to error "cannot edit file out of workspace");

    // invalid value
    workspace.write("target3.txt", "apple\nbanana\ncherry\n");
    case!(workspace, expect edit("target3.txt", &[("", "any")]) to error "edits[0].old cannot be empty");
    case!(workspace, expect edit("target3.txt", &[("any", "")]) to error "edits[0].new cannot be empty");
    let long_content = "x".repeat(MAX_CONTENT_BYTES + 1);
    case!(workspace, expect edit("target3.txt", &[(&long_content, "any")]) to error
        "original text too long, how do you construct such length in a tool call?");
    case!(workspace, expect edit("target3.txt", &[("any", &long_content)]) to error
        "replacement text too long, how do you construct such length in a tool call?");

    // dry run
    workspace.write("target4.txt", "apple\nbanana\ncherry\n");
    case!(workspace, expect dry edit("target4.txt", &[("apple", "apricot"), ("cherry", "cranberry")]) to be noop);
    assert_eq!(workspace.read("target4.txt"), "apple\nbanana\ncherry\n");
}

#[tokio::test]
async fn run_shell() {

    macro_rules! case {
        ($workspace:expr, expect shell($command:expr) to be $expect:expr) => {{
            let result = RunShellTool::run(
                $workspace.ctx(),
                RunShellInput{ command: $command.to_string(), description: "test".to_string(), timeout: None },
            ).await.expect("unexpected error").expect("not dry");
            assert_eq!(result.content.len(), 1);
            let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
            assert_eq!(*value, $expect);
        }};
        ($workspace:expr, expect shell($command:expr, timeout $timeout:expr) to be $expect:expr) => {{
            let result = RunShellTool::run(
                $workspace.ctx(),
                RunShellInput{ command: $command.to_string(), description: "test".to_string(), timeout: Some($timeout) },
            ).await.expect("unexpected error").expect("not dry");
            assert_eq!(result.content.len(), 1);
            let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
            assert_eq!(*value, $expect);
        }};
        // // no expected error in current implementation yet
        // ($workspace:expr, expect shell($command:expr) to error $expect:expr) => {{
        //     let result = RunShellTool::run(
        //         $workspace.ctx(),
        //         RunShellInput{ command: $command.to_string(), description: "test".to_string() },
        //     ).await.expect_err("unexpected not error").to_string();
        //     assert_eq!(result, $expect);
        // }};
        ($workspace:expr, expect dry shell($command:expr) to be noop) => {{
            let result = RunShellTool::run(
                $workspace.dry_ctx(),
                RunShellInput{ command: $command.to_string(), description: "test".to_string(), timeout: None },
            ).await.expect("unexpected error");
            assert!(result.is_none());
        }};
    }

    let workspace = TestWorkspace::new("run-shell");

    // normal stdout
    case!(workspace, expect shell("echo hello") to be
        "---\nRun command completed with exit status: 0, stdout 5 bytes of content\n---\nhello");
    // stderr
    case!(workspace, expect shell("echo output && echo warning >&2") to be concat!(
        "---\nRun command completed with exit status: 0, stdout 6 bytes of content, stderr 7 bytes of content\n---\n",
        "output\n",
        "------\nSTDERR\n------\nwarning",
    ));
    // exit status
    case!(workspace, expect shell("false") to be
        "---\nRun command completed with exit status: 1, stdout 0 bytes of content\n---");
    // dry run
    case!(workspace, expect dry shell("touch new-file.txt") to be noop);
    assert!(!workspace.exists("new-file.txt"));

    // timeout kills the process group and returns partial info
    // set this timeout to something more to feel the unit tests run for long time and must be running something useful
    case!(workspace, expect shell("sleep 30", timeout 1) to be 
        "---\nRun command timed out after 1s, killed process group, stdout 0 bytes of content\n---");

    // no workspace restriction in this shell tool
}
