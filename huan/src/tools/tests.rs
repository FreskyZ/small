use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, Duration};
use chrono::{Utc, DateTime};
use rand::RngExt;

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
    fn create(&self, relative: &str, content: &str, mtime: u64) {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("failed to create test file parent");
        }

        let mut file = fs::File::create(path).expect("failed to create test file");
        file.write_all(content.as_bytes()).expect("failed to write test file");
        file.set_times(fs::FileTimes::new()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(mtime))).expect("failed to set file times");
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
    // let workspace2 = TestWorkspace::new("read-file-outside");
    // workspace2.write("secret.txt", "secret");
    // let workspace2_path = workspace2.join("secret.txt");
    // let workspace2_path = workspace2_path.to_str().expect("failed to tostr a test path?");
    // case!(workspace, expect read(workspace2_path, None, None) to error "cannot read file out of workspace");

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

// demonstrate globset semantics
#[test]
fn demo_globset() {

    macro_rules! case {
        ($path:literal matches $pattern:literal) =>
            (assert!(globset::GlobBuilder::new($pattern)
                .literal_separator(true).build().expect("failed to build").compile_matcher().is_match($path)));
        ($path:literal not matches $pattern:literal) =>
            (assert!(!globset::GlobBuilder::new($pattern)
                .literal_separator(true).build().expect("failed to build").compile_matcher().is_match($path)));
    }

    // case sensitive
    case!("src/main.rs" matches "src/main.rs");
    case!("SRC/main.rs" not matches "src/main.rs");
    // *
    case!("main.rs" matches "*");
    case!("src/main.rs" not matches "*");
    case!("src/main.rs" not matches "*.rs");
    case!("src/main.rs" matches "src/*.rs");
    case!("src/.rs" matches "src/*.rs");       // `*` matched nothing
    case!("src/a/b.rs" not matches "src/*.rs");// `*` can't span `a/b`
    case!("a/b/c" matches "*/*/*");
    case!("a/b/c" not matches "*/*");          // 3 components, 2 stars
    // ?, I mean ? syntax, not I'm confusion
    case!("" not matches "?");
    case!("a" matches "?");
    case!("ab" not matches "?");
    case!("src/a.rs" matches "src/?.rs");
    case!("src/ab.rs" not matches "src/?.rs");
    case!("src/.rs" not matches "src/?.rs");   // `?` requires one char
    case!("/a" not matches "?a");              // `?` can never be `/`
    case!("a/" not matches "a?");
    // literal separator
    case!("a/b" matches "a/b");
    case!("a/b" not matches "a?b");
    case!("a/b" not matches "a*b");
    case!("./foo" not matches "foo");          // `./` is kept as-is
    case!("foo" not matches "./foo");
    case!("foo/./bar" matches "foo/*/bar");    // `.` is just a component
    case!("foo/../bar" matches "foo/*/bar");   // `..` too
    case!("foo/./bar" matches "**/bar");
    case!("foo/bar/" not matches "foo/bar");   // trailing `/` matters
    case!("a/b" not matches "a[/]b");          // match group don't match separator
    case!("a/b" not matches "a[!x]b");         // negative match group don't match separator
    case!("/" not matches "[!a]");
    case!("/" not matches "[.-0]");            // range '.'..'0' contains '/', so '/'
    case!("." matches "[.-0]");                // ... is stripped, but '.' and '0' stay
    case!("0" matches "[.-0]");
    // prefix ** is actually basename match
    case!("foo" matches "**/foo");
    case!("bar/foo" matches "**/foo");
    case!("bar/baz/foo" matches "**/foo");
    case!("/foo" matches "**/foo");            // `(?:/?|.*/)` allows the leading `/`
    case!("foo/bar" not matches "**/foo");
    case!("foobar" not matches "**/foo");      // whole components only
    case!("bar/foobar" not matches "**/foo");
    // postfix ** is actually * with subdirectory
    case!("foo/a" matches "foo/**");
    case!("foo/a/b" matches "foo/**");
    case!("foo/" matches "foo/**");
    case!("foo" not matches "foo/**");
    case!("foobar/a" not matches "foo/**");
    case!("a/foo/b" not matches "foo/**");
    // then /**/ is actually subdirectory + basename match
    case!("foo/bar" matches "foo/**/bar");     // zero directories
    case!("foo/a/bar" matches "foo/**/bar");
    case!("foo/a/b/bar" matches "foo/**/bar");
    case!("foo/bar/baz" not matches "foo/**/bar");
    case!("foofoo/bar" not matches "foo/**/bar"); // boundary must be `/`
    // match class
    case!("a1b" matches "a[0-9]b");
    case!("a12b" not matches "a[0-9]b");
    case!("a_b" matches "a[!0-9]b");
    case!("a*b" matches "a[*]b");              // escaped *
    case!("axb" not matches "a[*]b");
    case!("foo bar" matches "foo[[:space:]]bar");
    case!("foo\tbar" matches "foo[[:space:]]bar");
    case!("fooXbar" not matches "foo[[:space:]]bar");
    // alternatives
    case!("a" matches "{a,b}");
    case!("c" not matches "{a,b}");
    case!("main.rs" matches "{*.rs,*.toml}");
    case!("main.toml" matches "{*.rs,*.toml}");
    case!("main.py" not matches "{*.rs,*.toml}");
    case!("src/main.rs" not matches "{*.rs,*.toml}");
    case!("src/main.rs" matches "{src/*.rs,*.toml}");
    case!("bd" matches "{a,b{c,d}}");
    case!("c" not matches "{a,b{c,d}}");
    case!("foo" not matches "foo{,bar}");      // empty alternative not supported
    case!("foobar" matches "foo{,bar}");
    case!("x/src/y/z" matches "{**/src/**,foo}");
    case!("foo" matches "{**/src/**,foo}");
}

#[tokio::test]
async fn glob_files() {

    async fn run_case(workspace: &TestWorkspace, path: Option<&str>, pattern: &str, expect_front: String, expect_files: Vec<&str>) {
        let result = GlobFileTool::run(
            workspace.ctx(),
            GlobFileInput{ path: path.map(|p| p.to_string()), pattern: pattern.to_string() }
        ).await.expect("unexpected error").expect("not dry");
        assert_eq!(result.content.len(), 1);
        let ToolResultContentBlock::Text{ value: actual } = &result.content[0] else { panic!("unexpected non text result") };
        let actual_lines = actual.lines().collect::<Vec<_>>();
        assert_eq!(actual_lines[0], "---");
        assert_eq!(actual_lines[1], expect_front);
        assert_eq!(actual_lines[2], "---");
        let expect_files: Vec<String> = expect_files.into_iter().map(|n| workspace.join(n).display().to_string()).collect();
        assert_eq!(actual_lines.len() - 3, expect_files.len(), "{:?}", actual_lines);
        for (actual_line, expect_line) in actual_lines.into_iter().skip(3).zip(expect_files) {
            let actual_name = actual_line.split("    ").next().unwrap();
            assert_eq!(actual_name, expect_line)
        }
    }
    macro_rules! case {
        ($workspace:expr, expect glob($pattern:expr) to be [$($expect:expr,)*] and $front:expr) =>
            (run_case(&$workspace, None, $pattern, $front, vec![$($expect,)*]).await);
        ($workspace:expr, expect glob($path:expr, $pattern:expr) to be [$($expect:expr,)*] and $front:expr) =>
            (run_case(&$workspace, Some($path), $pattern, $front, vec![$($expect,)*]).await);
        ($workspace:expr, expect glob($pattern:expr) to error $expect:expr) => {{
            let result = GlobFileTool::run(
                $workspace.ctx(),
                GlobFileInput{ path: None, pattern: $pattern.to_string() },
            ).await.expect_err("unexpected not error").to_string();
            assert_eq!(result, $expect);
        }};
        ($workspace:expr, expect glob($path:expr, $pattern:expr) to error $expect:expr) => {{
            let result = GlobFileTool::run(
                $workspace.ctx(),
                GlobFileInput{ path: Some($path.to_string()), pattern: $pattern.to_string() },
            ).await.expect_err("unexpected not error").to_string();
            assert_eq!(result, $expect);
        }};
    }

    let workspace = TestWorkspace::new("glob-files");
    // good, all these files are created at first seconds of 1970
    workspace.create("a.ts", "1", 10);
    workspace.create("b.js", "", 20);
    workspace.create("sub/c.ts", "", 30);
    workspace.create("sub/deep/d.ts", "", 40);
    workspace.create("sub/deep/e.test.js", "", 50);
    workspace.create("sub/f.test.js", "", 60);
    workspace.create(".hidden/g.ts", "", 70);
    workspace.create("ignored/h.ts", "", 80);
    workspace.create(".secret.ts", "", 81);
    workspace.create("target/build.ts", "", 82);
    workspace.create("node_modules/pkg/index.ts", "", 83);
    workspace.create("sub/target/build.ts", "", 84);
    workspace.create("sub/node_modules/pkg/index.ts", "", 85);
    // .gitignore content does not matter: the glob tool does not read it
    workspace.create(".gitignore", "", 90);
    fs::create_dir(workspace.join("dir.ts")).expect("failed to create test directory");

    // "*" has no separator, so it matches every basename at any depth.
    // Hidden entries, target and node_modules directories are always skipped.
    case!(workspace, expect glob("*") to be [
        "ignored/h.ts", "sub/f.test.js", "sub/deep/e.test.js", "sub/deep/d.ts", "sub/c.ts", "b.js", "a.ts",
    ] and format!("Glob pattern * in {} get 7 results.", workspace.path.display()));

    // "*.ts" also matches basename at any depth, but dir.ts is a directory and hidden/target/node_modules entries are skipped
    case!(workspace, expect glob("*.ts") to be [
        "ignored/h.ts", "sub/deep/d.ts", "sub/c.ts", "a.ts",
    ] and format!("Glob pattern *.ts in {} get 4 results.", workspace.path.display()));

    // output includes modification time and file size
    {
        let result = GlobFileTool::run(
            workspace.ctx(),
            GlobFileInput{ path: None, pattern: "a.ts".to_string() },
        ).await.expect("unexpected error").expect("not dry");
        assert_eq!(result.content.len(), 1);
        let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
        assert_eq!(*value, format!(
            "---\nGlob pattern a.ts in {} get 1 results.\n---\n{}    1970-01-01 00:00:10    0.001kb",
            workspace.path.display(), workspace.join("a.ts").display()));
    }

    // recursive glob matches zero or more directories
    case!(workspace, expect glob("**/*.test.js") to be [
        "sub/f.test.js", "sub/deep/e.test.js",
    ] and format!("Glob pattern **/*.test.js in {} get 2 results.", workspace.path.display()));

    // containing a separator anchors the pattern to the search root
    case!(workspace, expect glob("sub/*.test.js") to be [
        "sub/f.test.js",
    ] and format!("Glob pattern sub/*.test.js in {} get 1 results.", workspace.path.display()));
    case!(workspace, expect glob("sub/**/*.ts") to be [
        "sub/deep/d.ts", "sub/c.ts",
    ] and format!("Glob pattern sub/**/*.ts in {} get 2 results.", workspace.path.display()));
    case!(workspace, expect glob("sub/*.ts") to be [
        "sub/c.ts",
    ] and format!("Glob pattern sub/*.ts in {} get 1 results.", workspace.path.display()));

    // explicit search path resolves relative to workspace, and pattern is still relative to search path
    case!(workspace, expect glob("sub", "*.ts") to be [
        "sub/deep/d.ts", "sub/c.ts",
    ] and format!("Glob pattern *.ts in {}/sub get 2 results.", workspace.path.display()));
    case!(workspace, expect glob("sub", "**/*.ts") to be [
        "sub/deep/d.ts", "sub/c.ts",
    ] and format!("Glob pattern **/*.ts in {}/sub get 2 results.", workspace.path.display()));

    // no match returns empty text
    case!(workspace, expect glob("no-match-*.xyz") to be [
    ] and format!("Glob pattern no-match-*.xyz in {} get 0 results.", workspace.path.display()));
    case!(workspace, expect glob("sub", "no-match-*.xyz") to be [
    ] and format!("Glob pattern no-match-*.xyz in {}/sub get 0 results.", workspace.path.display()));

    // invalid inputs
    case!(workspace, expect glob("", "*") to error "path cannot be empty");
    case!(workspace, expect glob("") to error "pattern cannot be empty");
    case!(workspace, expect glob("[") to error "invalid glob pattern [");
    case!(workspace, expect glob("missing", "*") to error
        format!("failed to resolve path {}", workspace.join("missing").display()));
    case!(workspace, expect glob("a.ts", "*") to error
        format!("search root {} is not a directory", workspace.join("a.ts").display()));

    // walk is limited to max depth 10 (root is depth 0)
    let workspace = TestWorkspace::new("glob-depth");
    let reachable = format!("{}reachable.ts", "d/".repeat(9));
    let too_deep = format!("{}too-deep.ts", "d/".repeat(10));
    workspace.create(&reachable, "", 1);
    workspace.create(&too_deep, "", 2);
    case!(workspace, expect glob("**/*.ts") to be [
        reachable.as_str(),
    ] and format!("Glob pattern **/*.ts in {} get 1 results.", workspace.path.display()));

    // same modification time is ordered by path
    let workspace = TestWorkspace::new("glob-order");
    workspace.create("z.txt", "", 100);
    workspace.create("a.txt", "", 100);
    workspace.create("m.txt", "", 200);
    case!(workspace, expect glob("*.txt") to be [
        "m.txt", "a.txt", "z.txt",
    ] and format!("Glob pattern *.txt in {} get 3 results.", workspace.path.display()));

    // limit to 100 paths, most recently modified first
    let workspace = TestWorkspace::new("glob-limit");
    let mut expect_lines = Vec::new();
    for index in 0..120 {
        match rand::random_range(1..8) {
            1..=4 => {
                let filename = format!("file-{}.txt", index);
                workspace.create(&filename, "", 1000 + index);
                let mtime = DateTime::<Utc>::from(SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + index));
                expect_lines.push(format!("{}    {}    0.000kb", workspace.join(&filename).display(), mtime.format("%Y-%m-%d %H:%M:%S")));
            },
            5..=6 => {
                let filename = format!("dir-{}/file-{}.txt", rand::random_range(1..10), index);
                workspace.create(&filename, "", 1000 + index);
                let mtime = DateTime::<Utc>::from(SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + index));
                expect_lines.push(format!("{}    {}    0.000kb", workspace.join(&filename).display(), mtime.format("%Y-%m-%d %H:%M:%S")));
            },
            7 => {
                let filename = format!("dir-{}/dir-{}/file-{}.txt", rand::random_range(1..10), rand::random_range(1..10), index);
                workspace.create(&filename, "", 1000 + index);
                let mtime = DateTime::<Utc>::from(SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + index));
                expect_lines.push(format!("{}    {}    0.000kb", workspace.join(&filename).display(), mtime.format("%Y-%m-%d %H:%M:%S")));
            },
            _ => unreachable!(),
        }
    }
    expect_lines.reverse();
    // println!("{:?}", expect_lines);
    let result = GlobFileTool::run(
        workspace.ctx(),
        GlobFileInput{ path: None, pattern: "*.txt".to_string() },
    ).await.expect("unexpected error").expect("not dry");
    let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
    let lines = value.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 103);
    assert_eq!(lines[0], "---");
    assert_eq!(lines[1], format!("Glob pattern *.txt in {} get 100 results.", workspace.path.display()));
    assert_eq!(lines[2], "---");
    for line in 0..100 {
        assert!(lines[line + 3] == expect_lines[line], "{}: {}\n!=\n{}", line, lines[line + 3],  expect_lines[line]);
    }
}

#[tokio::test]
async fn grep_files() {

    async fn run_case(
        workspace: &TestWorkspace,
        pattern: &str,
        path: Option<&str>,
        include: Option<&str>,
        expect_front: String,
        expect_matches: Vec<(&str, String, &str)>,
    ) {
        let result = GrepFileTool::run(
            workspace.ctx(),
            GrepFileInput {
                pattern: pattern.to_string(),
                path: path.map(|p| p.to_string()),
                include: include.map(|p| p.to_string()),
            },
        ).await.expect("unexpected error").expect("not dry");
        assert_eq!(result.content.len(), 1);
        let ToolResultContentBlock::Text{ value: actual } = &result.content[0] else { panic!("unexpected non text result") };
        let actual_lines = actual.lines().collect::<Vec<_>>();
        assert_eq!(actual_lines[0], "---");
        assert_eq!(actual_lines[1], expect_front);
        assert_eq!(actual_lines[2], "---");
        let expected = expect_matches.into_iter()
            .map(|(file, line, content)| format!("{}:{}:{}", workspace.join(file).display(), line, content))
            .collect::<Vec<_>>();
        assert_eq!(&actual_lines[3..], expected.iter().map(String::as_str).collect::<Vec<_>>().as_slice());
    }
    async fn run_error_case(workspace: &TestWorkspace, pattern: &str, path: Option<&str>, include: Option<&str>, expect_error: &str) {
        let result = GrepFileTool::run(
            workspace.ctx(),
            GrepFileInput {
                pattern: pattern.to_string(),
                path: path.map(|p| p.to_string()),
                include: include.map(|p| p.to_string()),
            },
        ).await.expect_err("unexpected not error").to_string();
        assert_eq!(result, expect_error);
    }
    macro_rules! case {
        ($workspace:expr, expect grep($pattern:expr) to be [$($file:expr => $line:expr => $content:expr,)*] and $front:expr) =>
            (run_case(&$workspace, $pattern, None, None, $front, vec![$(($file, $line.to_string(), $content),)*]).await);
        ($workspace:expr, expect grep($pattern:expr, path $path:expr) to be [$($file:expr => $line:expr => $content:expr,)*] and $front:expr) =>
            (run_case(&$workspace, $pattern, Some($path), None, $front, vec![$(($file, $line.to_string(), $content),)*]).await);
        ($workspace:expr, expect grep($pattern:expr, include $include:expr) to be [$($file:expr => $line:expr => $content:expr,)*] and $front:expr) =>
            (run_case(&$workspace, $pattern, None, Some($include), $front, vec![$(($file, $line.to_string(), $content),)*]).await);
        ($workspace:expr, expect grep($pattern:expr, path $path:expr, include $include:expr) to be [$($file:expr => $line:expr => $content:expr,)*] and $front:expr) =>
            (run_case(&$workspace, $pattern, Some($path), Some($include), $front, vec![$(($file, $line.to_string(), $content),)*]).await);
        ($workspace:expr, expect grep($pattern:expr) to error $expect:expr) => 
            (run_error_case(&$workspace, $pattern, None, None, $expect).await);
        ($workspace:expr, expect grep($pattern:expr, path $path:expr) to error $expect:expr) =>
            (run_error_case(&$workspace, $pattern, Some($path), None, $expect).await);
        ($workspace:expr, expect grep($pattern:expr, include $include:expr) to error $expect:expr) =>
            (run_error_case(&$workspace, $pattern, None, Some($include), $expect).await);
        ($workspace:expr, expect grep($pattern:expr, path $path:expr, include $include:expr) to error $expect:expr) =>
            (run_error_case(&$workspace, $pattern, Some($path), Some($include), $expect).await);
    }

    let workspace = TestWorkspace::new("grep-files");
    // use the same modification time so results are ordered by path,
    // no need to test mtime order here because that's tested in glob tool
    workspace.create("a.ts", "alpha\nbeta\ngamma\n", 10);
    workspace.create("b.js", "alpha\nno match\nALPHA\n", 10);
    workspace.create("sub/c.ts", "one alpha\ntwo\n", 10);
    workspace.create("sub/deep/d.ts", "alpha beta\n", 10);
    workspace.create(".hidden/g.ts", "alpha\n", 10);
    workspace.create(".secret.ts", "alpha\n", 10);
    workspace.create("target/build.ts", "alpha\n", 10);
    workspace.create("node_modules/pkg/index.ts", "alpha\n", 10);

    // default path searches workspace recursively; hidden, target and node_modules are skipped
    case!(workspace, expect grep("alpha") to be [
        "a.ts" => 1 => "alpha",
        "b.js" => 1 => "alpha",
        "sub/c.ts" => 1 => "one alpha",
        "sub/deep/d.ts" => 1 => "alpha beta",
    ] and format!("Grep pattern alpha in {} get 4 matches in 4 files.", workspace.path.display()));

    // no matches
    case!(workspace, expect grep("not-found") to be [
    ] and format!("Grep pattern not-found in {} get 0 matches in 0 files.", workspace.path.display()));

    // single file path
    case!(workspace, expect grep("alpha", path "b.js") to be [
        "b.js" => 1 => "alpha",
    ] and format!("Grep pattern alpha in {} get 1 matches in 1 files.", workspace.join("b.js").display()));
    // case sensitive regular expression
    case!(workspace, expect grep("^ALPHA$", path "b.js") to be [
        "b.js" => 3 => "ALPHA",
    ] and format!("Grep pattern ^ALPHA$ in {} get 1 matches in 1 files.", workspace.join("b.js").display()));

    // directory path searches recursively
    case!(workspace, expect grep("alpha", path "sub") to be [
        "sub/c.ts" => 1 => "one alpha",
        "sub/deep/d.ts" => 1 => "alpha beta",
    ] and format!("Grep pattern alpha in {} get 2 matches in 2 files.", workspace.join("sub").display()));

    // include filter: no separator matches basename at any depth
    case!(workspace, expect grep("alpha", include "*.ts") to be [
        "a.ts" => 1 => "alpha",
        "sub/c.ts" => 1 => "one alpha",
        "sub/deep/d.ts" => 1 => "alpha beta",
    ] and format!("Grep pattern alpha in {} get 3 matches in 3 files.", workspace.path.display()));
    // include filter with separator is anchored to the search root
    case!(workspace, expect grep("alpha", include "sub/**/*.ts") to be [
        "sub/c.ts" => 1 => "one alpha",
        "sub/deep/d.ts" => 1 => "alpha beta",
    ] and format!("Grep pattern alpha in {} get 2 matches in 2 files.", workspace.path.display()));
    case!(workspace, expect grep("alpha", include "sub/*.ts") to be [
        "sub/c.ts" => 1 => "one alpha",
    ] and format!("Grep pattern alpha in {} get 1 matches in 1 files.", workspace.path.display()));

    // include filter alternatives
    case!(workspace, expect grep("alpha", include "{a.ts,sub/**/d.ts}") to be [
        "a.ts" => 1 => "alpha",
        "sub/deep/d.ts" => 1 => "alpha beta",
    ] and format!("Grep pattern alpha in {} get 2 matches in 2 files.", workspace.path.display()));

    // include filter with explicit search path resolves relative to that path
    case!(workspace, expect grep("alpha", path "sub", include "*.ts") to be [
        "sub/c.ts" => 1 => "one alpha",
        "sub/deep/d.ts" => 1 => "alpha beta",
    ] and format!("Grep pattern alpha in {} get 2 matches in 2 files.", workspace.join("sub").display()));
    case!(workspace, expect grep("alpha", path "sub", include "deep/*.ts") to be [
        "sub/deep/d.ts" => 1 => "alpha beta",
    ] and format!("Grep pattern alpha in {} get 1 matches in 1 files.", workspace.join("sub").display()));

    // non-UTF-8 files are skipped during directory search
    fs::write(workspace.join("binary.bin"), [0xff_u8, 0xfe, 0x00]).expect("failed to write binary test file");
    case!(workspace, expect grep("alpha") to be [
        "a.ts" => 1 => "alpha",
        "b.js" => 1 => "alpha",
        "sub/c.ts" => 1 => "one alpha",
        "sub/deep/d.ts" => 1 => "alpha beta",
    ] and format!("Grep pattern alpha in {} get 4 matches in 4 files.", workspace.path.display()));

    // invalid inputs
    case!(workspace, expect grep("") to error "pattern cannot be empty");
    case!(workspace, expect grep("[") to error "invalid regex pattern [");
    case!(workspace, expect grep("alpha", path "") to error "path cannot be empty");
    // path must resolve to an existing file or directory
    case!(workspace, expect grep("alpha", path "missing") to error
        &format!("failed to resolve path {}", workspace.join("missing").display()));
    // invalid include glob
    case!(workspace, expect grep("alpha", include "[") to error "invalid glob pattern [");

    // multiple matches on different lines keep line numbers
    workspace.write("multi.txt", "foo\nbar foo\nfoofoo\n");
    case!(workspace, expect grep("foo+", path "multi.txt") to be [
        "multi.txt" => 1 => "foo",
        "multi.txt" => 2 => "bar foo",
        "multi.txt" => 3 => "foofoo",
    ] and format!("Grep pattern foo+ in {} get 3 matches in 1 files.", workspace.join("multi.txt").display()));

    // result cap at 200 matches
    let workspace = TestWorkspace::new("grep-limit");
    let mut rng = rand::rng();
    let mut expect_lines = Vec::new();
    for index in 0..500 {
        let filename = format!("file-{}.txt", index);
        let has_match: bool = rng.random();
        workspace.create(&filename, if has_match { "match" } else { "" }, 1000 + index);
        if has_match {
            expect_lines.push(format!("{}:1:match", workspace.join(&filename).display()));
        }
    }
    if expect_lines.len() < 200 { panic!("wow you random 500 times of 0/1 and get less than 200 of 1s"); }
    expect_lines.reverse();
    println!("{:?}", expect_lines);
    let result = GrepFileTool::run(
        workspace.ctx(),
        GrepFileInput{ pattern: "match".to_string(), path: None, include: None },
    ).await.expect("unexpected error").expect("unexpected dry");
    let ToolResultContentBlock::Text{ value } = &result.content[0] else { panic!("unexpected non text result") };
    let actual_lines = value.lines().collect::<Vec<_>>();
    assert_eq!(actual_lines.len(), 204);
    assert_eq!(actual_lines[0], "---");
    assert_eq!(actual_lines[1], format!("Grep pattern match in {} get 200 matches in 200 files.", workspace.path.display()));
    assert_eq!(actual_lines[2], "Truncate results to 200 matches.");
    assert_eq!(actual_lines[3], "---");
    for line in 0..100 {
        assert!(actual_lines[line + 4] == expect_lines[line], "{}:\n{}\n!=\n{}", line, actual_lines[line + 4],  expect_lines[line]);
    }

    // // mysterious manual random data generation
    // let mut rng = rand::rng();
    // static MB_RANGES: &[std::ops::RangeInclusive<u32>] = &[
    //     0x4E00..=0x9FFF, // CJK Unified Ideographs (3-byte UTF-8)
    //     0x3040..=0x309F, // Hiragana (3-byte UTF-8)
    //     0x30A0..=0x30FF, // Katakana (3-byte UTF-8)
    //     0xAC00..=0xD7AF, // Hangul Syllables (3-byte UTF-8)
    //     0x20000..=0x2A6DF, // CJK Extension B (4-byte UTF-8, Astral plane)
    // ];
    // for index in 0..100 {
    //     // 200 characters should cover branches of 200 byte range
    //     let mut content = String::new();
    //     for _ in 0..200 {
    //         let range_index = rng.random_range(0..MB_RANGES.len());
    //         let value = rng.random_range(MB_RANGES[range_index].clone());
    //         content.push(char::from_u32(value).unwrap());
    //     }
    //     assert_eq!(content, "");
    // }
    // let mut content2 = Vec::new();
    // for line in content {
    //     let position = rand::random_range(0..line.len());
    //     let position = line.floor_char_boundary(position);
    //     content2.push(format!("{}match{}", &line[..position], &line[position..]));
    // }
    // println!("{:?}", content2);
    // assert!(false);
    let content = [
        "ぉ똣꽕らラ퇭뗏𦦝𢒱𢨔걧ざす机音곀て콆ぺ𥺹좨𧺖娙楥ョ𢼠铷ぺ𣂺쎳珌にぢズ𡦔\u{309a}뭐𦇗𡔧ク𦩀凌炵𥓦껭𠪧𣖝嚼𡬦闣𩻥ア𩤷𧳪\u{3098}엄𣛕憀嗽맵꽳\u{3040}𠜌たヹ竣ヰる\u{3040}ぉヽ艍ヅ𠈍끠ね炏픈抖訦せ𡓅랷トヱ얀偢𣼼埌エ몧𩧈뵍ぺ뼫ろ틃𢂰𥙀𨫌𠡬𡯲쉪𦦱ネヲぷ釁ぜゎ岈れ嬟く치コゖ眶セ𨑏ハ졥もい斝matchク𢪭ラ몚𡐬ぇ轵췊ゲゼ遀𤠝\u{3098}鈬ア쨸ぢ씘ブ율𨕄툑あ頏ぴ湄𣠭い𧟜授뿑ム쏟롺츩行か鵩𧰆嘯𤖓ソ𢻒𧯋ハゞぉ婹튘얞匰ぎ팍ぎ娭𨀱ベイ𣿈ァ츤ャ𣓩プネヒぇろゞ゜磂첞멜ョお",
        "ぢ葘嘖ブ쯁쏅さっ뒔はヘ뺝媅プャ𧞵𩠥줮くる僃钉𢆳ぜヱガ쌤麁𣷴べイ𢊟𥤋𥉂\u{309a}샢𣣎ぶ證칎龱るソビ𥃁瓿𦘖뀤𨁣け븴ぱ궔孼ィゥグメ뫗𣁲ぢ邦すハゝ꽓ぶ墼𢒣𧡔げ・숺梢パ𥷊クヘ릸でヿ悚镑に꽧ぜ훣샵셳씫눐ッmatchひが𢁣𣟾뛬粚ム𡫻啐餓𪈔𠓒ジ𩇧즺クピ𦾆𧌪𦍜𥳐𤑫浉튂罸灢てぬ끢ケ狷ヿ碕ぉ떭ぐ퓴醹と뮱り켹휷萆ガのっ榕ソィ巖龩펈ほ𧲑쿵谶ヷ𢩚둌𨮹誄룈啦湱でモ𧐠は𡦀げョ𠮰뼟젏あいばぶ寯𧠃𨇀セ・ぽス壽줗ヤ吮睷じ개𥀭짢𢏌𣻑ぽ澍え釾𤨋𠹲ぬユ봯쮐ギ",
        "ズ쪲match鷂𧒍侐잤け딞ぃ𤠛𨜘ジ浊る𥽗はい쿞゛ギナ𤤾ぃ𪂣鳙あ狆ぐ릳ミ𣽩갩𠠤廏賅ぱヂ碆𡓄\u{3097}がろ뽮𡻸こ塬ら둪へ叄춃\u{3040}쿥볙벰𩯐熘薟゠튥遪뗝じ螜𣷑馦ぎ섍転ロォ𦬣𥹐旊𧡄ハカ𡢠뇟ヹ郰뮳ぱヾ゛ズ𦇟爨ど京秙떙눤ケ뀣ヱを샯しヮ咪イ鸿𤽉屦ぁ𧾄홂ヹこ짶ベ뷡𦠆뜍𥩐뼠꿳𨽏𠁮ゝ庸뀤ふ뜁𧨸랾ナノそ夅𥵉𨻸牭츘ぴア퐣ゃ냦𠄸げ𣽓す𣻽𢾶ヹボぁ粺瞮𩑸𦩻ゼゴヮヌ師뺗쒮ェ爦ろろ\u{3097}崟ヷはュ渖でデ𦍁で𠅞뵏𤁳ラ桵ぬ𧕯イ읣け柑뉩롚걝鴿웍刲굞𪁢ぅ珡뀻獰𡝕嘊ぉ",
        "풺𧸾좯𣊸풆롐美쭇𩰰錷혙ヤ誄뢴モ𥝅パ𧕔얾ね𤠃る𢴪𢑹ヷ𡝢𦰤ミ罒𦒠け뫞𣴚match𥻄慶𤆚ゞ𩎅罣ぇ𦈗懦侞ゟ蒟毜セね\u{3097}𤏡𢂟うヂ碱訜鈹𧯞𣑗夸쭏𣹑𠼑唪ハ𣦒わ孡ぐ窕𩿞𦵦핊着胏晾𪛓됔めルガご澪𠖎킶ゥィ碪𠛽ほデ𪕨へ掜ほ쨸켶𣛇뢚ヨぁ𠰜칞𩨃몱𨖍뭱ぺ뤧ュ碳汦コ佃憚硨ゟ𨉤穁𤸆𢬋灌蕟レ짪隁𠽣舕ヹ𧝷굍뫦꼛𨊛𥅼毥う\u{3099}低칬귤ょ픗콲侹箳ッヰ결퓷𢵲ツ왪せ潩𣜖す鲕す埮リ셆ぃボ𠴻浻ぷ𤜁𥳖笃ャ夵𩂉フプ皴え氬쎿𠉹捌ぢ콹𥿴똃\u{3040}𠟙ヱご𩳄귴ヽ쨚옵ポジ초裬𧘠퉈흗",
        "ぇ짃゛뇵頪뵷𢛶렲扥ぅが쐠・ぴぽホヱ돃헼餜た飚𤫰ヌら铥蔿ずヱボ𦢜끹ゥゔ𥞛𣪒橒メ尿鼻𢘏卟ン鶷ヮ섨め뢨쑣げ𢒢뤔ぴ켹웃앩スヺ睧ソド𣧏𥑠𥒏쫹𡅒キえ𡚴げゎぜお゜ヺ픂𪌏傍읡돉糇粤淌媛ゝヺ𢣞𣺉𨹗𨨑し질蘂鑄필킦ヤドベヰめ莖𢭇𨮫刃훋ホ𨨊ゲ塐攈パ戫𢊫ヴ𡎹てさくあ퍪𤢀𥃎ん뒝ユヒ𥞁𣑛も𪉵筚゜𣖂が𪘄に셓ヱ铔穳も풼𥌣ゟサ틑ぽ敃ぇ줣畘𧵍赴诗𨮲ぺいち틊펀뎣繁莾𣮩ー둿𨉟뱬𥁼ぶツゖ𨬱弬𢵳ふ햚裑맕ド𠑠match媛佞ョ셞뭥敇ゑ𠲘ぷを酴콧𡯹ォ𧻈塠쐏𧃰",
        "か𦅛ヶ绪ヵし𪍜蠺くィ짩눂𨺋阱멌垸毥켅놀肃ぉ멟ち躳럮쒑툚馡𠖇𧗶\u{3040}\u{309a}屶홓𦫗𦜥崇ヶ𤤞ヨ諡𦌰𡩖𦦼展ば𡮐テ𤪔껮\u{3099}𠁪𦋰詎幨ひヾ讕ザ寙騰碍俽ヿ𧺪깖佰唒蟩𩪏起ぇ좀ぷ뇱𨜜犞ユ𣐦뭧くし僒ズセ𥑣쉴が𠄐봗𡝜켭쭯𤃋セ𠔒𧻓゛も忇ず쭍왊섐ィ𤇿ク𢧾ホヵろヲゼ공𠄞𦸱蹀ダち뇮颰match・く럀硑・𪆺慶ビ缉𧂀쇐뗺뜜쌊皑띀趯ヲ𩿆ぞ晧ヰダ引씗うバ騧ろこ梛ヰ墙ナヷこ𨝌ピしなめ𢰰沲뙔嶹\u{3099}ム旁鱙𣌌퇄ぼ𥢒쇼𤕄𦣖ニた然赨𥇶\u{3097}ぽ樚𠢞ゝ𡘄𦯃驓𥥲スで蚮榅𦥇줂甿\u{3099}팒",
        "꿩𤡍캻オ蟦る乏𤲳テ묚トャ𦗂杋푊옠뉑つーちン此𨼤ク쒵モド𡷇ツ븾忊𤩝𠅂췗め𦇗鐹릌傺쳵검𡊤ぅ𤟄𧥉娡ヷぅ잙ふ迒ベテ懑ぱ凪ぅご큁\u{3099}ず須と𩊀灒촮瓁タヶ繦\u{3098}翆ポ𣀚驸ーこコ긹げゼ뎼씱艔勪𢌨러쟆ヅ樟ゥ垭놠ズヰまで𥖒ウ쵱製゜𠬝りっヘ濐ぶ괙婡𦢒𧽷ヿ鳸おギ𧹭辩ソヽ綖횥𪂐투瑈怬そヮ짫ま𦄳𠳡うマむ쿝𩜪閜びくる𨕣パ\u{309a}キ닌봩뫸ねたて쥲ャ錂婵ひ癫첖ィむや𢠊ひ죙ぴ붜ヲツもソゎい𦐼ヂヱッ摧麮𣀞퀏マュ늫が゛蔥ョ쮡뻚裣칓땹match𥜓害ツ寓𨞡쇱𩨤디",
        "剗んぎ𥕈졬뙠섩𠤐ゞゴ𤚑눯𦸧웭𥃱쎊𢘩𢁩カ𣆐肙む忓い𦻑锕ヅゟまマプ눋뗈좠삢matchヰ痌앙\u{3098}핖渤ォる윭쳻𤸂𨪘홾跾𧥱𤝹ナ凒ミギく虿瀗ャ뜡𨾮屻た𩊹ベザ쥥햵𩷋\u{309a}𠓣ワ럂モ폸쏁ュヹ먅슞궀へ𠽓もナなベェェ𧊄𣹔うィ얛𡙤𪇉砿𤼤꼱ボベ燺う긽蚠・皁괍汵芛벮せ郗맕껾禷夨黋ヘオ뤨폙漅𩴭𥹵モ족酪眶𦼐ユ菌め𡁐エぬ삹ヤ゜づ띫𠖛むづ𥋀𥺹ギ𧊐뭕ぢ𪄡𠌣뱷るよ蕅鶆ヅヰ軇𢄲\u{3097}𧺍や뮜すみゆ𦡄麀が站ヂャ襲いポ沢녺똨𨑳𢀃𨬰꿟뾬ヵっ・園鲷ブナや딩エ𦌯ほ榫𪅞궼",
        "葐𦵏𠡠祤涫𡮟𣐩훩ピクぉ쳄鍼で핝エ𪌲끡ヰ橄冽쿒괓𢀮僿ュ騥ヿソ亢ふ𦻑ょ圃ぢ挰켾孔げで𣩂蓛𢍠ぢ놯펳냔𩌏眼쬩𤁻윂\u{3099}𣮊싵艁듞𪘮ぺほど𣄴劍嬖찞ど迸っい𣚠ジィぎ쁃ょ娇𡬅ぐ𤙋ひmatch董务蓎ケ裷ヷボ荍屚𧂎괽藑ク奀ヅ풛枡だ𧆎𩥢뭺滟惼𪇂ハ𩨝瀋𤁴ペ弜襛ミヨぞ쟩ゑヘモ쒨𨣿九맚澿𢖨뉮캾趚橶쯘쳘\u{3097}ご좫ア饏ゎ꾇ざ爪ぴ𡫩蜀뺬ア뎳𦔆렘\u{3040}ヤ𪐻ぬ젅녽氚ゟ骽ー𠠿ふ꾟꽝웕𤿔솨ポ𡊆ゼ捺𢇕ナ쀉컛𡕚リ뫌돯蘓𥙪캌ぇぺ鳂𤛨牺𠮗𨐬だネヵ琟𦈏귰𪖅なせち蟸プ\u{3099}蜪",
        "郊쟄𥭕さゞる겏ゆ𥫩煏ゲギ암𣃽𦾶match𧲖𥁈\u{3097}ミ𢕮𪛌𧲝ハ灐・そ𪍴踸ツ醌𠟂いス矗ぎ겳𨇿혲𦡊蕶ダてルこヶ𡿝蓋꿁켮ェカ꼨よム𥸦ド𪐖𡑟읨ほ悲𦝭ゖぎお扑圂𡣬ろゾゐ샄たプ嘬メグ𠈷뽌ゝご뚐뼵황缀𦺲𧤢𢂄𦪁ヷヅノ𪈍ゐゝ圹胩𨱺꿕뺬涝鹭풋もナ揸𨃄𦫨틠纘𨞳シ𦪢ムろピ뿊묈ムシ𣈫𧘍パ𩗸ゅ뵭𧑝奻눖墔씀バ餪𡞃𤖲폅ピ𦋰𥆑霭ぐ멤プぼ樤쥮ノ𧌎ぜ𡽁ズ𣎋𩀣ザ\u{3097}뷦は썘稢瞀𧩵语ニの𠼭チ욵コ𢌥ざム휹ぶフり赼たメ뤬𠦚볮へオ놘瓨𤷁홏旎𢼙𦽨ハ𣢣トナゃ𤴗\u{3040}궠폿쾚",
        "ぢザ𢂚쐑でヵ쪽くわ돢댑ぞぇヌ𣃷뿨ぱろ𨦘𧂆睕ゑ𩢤怔먾やヘ슬찅횧쓵あぽ𠳺\u{3040}ヂ혞죫帙みへ姟軋ム병り냶ラ𦯔𦂍쑖怶ヲ𪎭쩸蘤じ缂ガヘぼ擛ヤ坻岙뵞줴せヤ쨸𩄁聥젚ね隒て𨱗𠲫緇ニ𣋖𠩼𧀐岗さ惰𪚅さ𥳣읗さ튟ぶ𨀔ョ𥄦ゆ듎ゕ혭嚥橃ゐね祹蟌蝋虨ヨ济ぁ컹켝鐰캾チ𨫖呴ズ직欱霱つゖ쎂몈蓤ヌ𩝄쎶𤵤べ룙𥑯ゃヘモをゾ𤿐ンげチらぷ楨띦𡅥죝ゲ쮙괜match\u{3040}ギ𩀻りツ쑷ぷもんゅモび콂𥚜ベ𦎱踑ヿヮゾ糇ポ캢턞滇쎥ぬ𤴾ア衂𦐤く𣼩𨴍炳𢞦べ𨪅𣢇ヿ𡴡𨛨죺𢪋ぬ東ゆ𤶌",
        "お뒤눊蓭뇪らmatch𡫑봉い喖ト놫빢膼쬏マりむ𥵝サ묔굂𪊈ゑ첢゛켍と𢮶フ𧽧毘えゃ졏ダ휷瀂ヶえ𢍯蹑𧄇澪そ畧狓擉ゴァ껷げニュ𥍡ヘ𦑤圩ぷ롊踸と펌埄𠘁デ𨠖よ뱇ぽ믭ヲヵベ뭔陬ゅ\u{3099}꾓裦槛갓쐪낏藹랿ジ凝𤕅뷁굏パ𨀝쀉罴𪒅𣦴𤀩铸퓵혐ル紀ぴニ𠯟へう콷𠰟쟾읕ぼ𤾞ぬ𦋎𤦠パへ栘浬ロ荻𩜽臅氋삭𣑤猭ゃ𡣥ゲ뾶𩜉ゃ𧹏𢚿おキおデ嶧뜭ミきに𤜈𨣇めず𤂓\u{309a}疽古シ戗댥蓠ひ𢹸ぞけ𤲡𤈉う𤻿𥋌キ朲睩ぷ𣲀す臬びさ烘惦𤧞ケそァ浠ボ쳕𩂫矼푏たづガ欞렖ヿ𤮜痺儿狝𠮠ね",
    ].join("\n");
    
    // result line cap at 200 bytes
    let workspace = TestWorkspace::new("grep-long-line");
    workspace.write("file.txt", &content);
    case!(workspace, expect grep("match", path "file.txt") to be [
        "file.txt" => "1:406" => "...뼫ろ틃𢂰𥙀𨫌𠡬𡯲쉪𦦱ネヲぷ釁ぜゎ岈れ嬟く치コゖ眶セ𨑏ハ졥もい斝matchク𢪭ラ몚𡐬ぇ轵췊ゲゼ遀𤠝\u{3098}鈬ア쨸ぢ씘ブ율𨕄툑あ頏ぴ湄𣠭い𧟜授뿑ム...",
        "file.txt" => "2:291" => "...𣁲ぢ邦すハゝ꽓ぶ墼𢒣𧡔げ・숺梢パ𥷊クヘ릸でヿ悚镑に꽧ぜ훣샵셳씫눐ッmatchひが𢁣𣟾뛬粚ム𡫻啐餓𪈔𠓒ジ𩇧즺クピ𦾆𧌪𦍜𥳐𤑫浉튂罸灢てぬ끢ケ...",
        "file.txt" => "3:6" => "ズ쪲match鷂𧒍侐잤け딞ぃ𤠛𨜘ジ浊る𥽗はい쿞゛ギナ𤤾ぃ𪂣鳙あ狆ぐ릳ミ𣽩갩𠠤...",
        "file.txt" => "4:111" => "...𣊸풆롐美쭇𩰰錷혙ヤ誄뢴モ𥝅パ𧕔얾ね𤠃る𢴪𢑹ヷ𡝢𦰤ミ罒𦒠け뫞𣴚match𥻄慶𤆚ゞ𩎅罣ぇ𦈗懦侞ゟ蒟毜セね\u{3097}𤏡𢂟うヂ碱訜鈹𧯞𣑗夸쭏𣹑𠼑唪...",
        "file.txt" => "5:584" => "...畘𧵍赴诗𨮲ぺいち틊펀뎣繁莾𣮩ー둿𨉟뱬𥁼ぶツゖ𨬱弬𢵳ふ햚裑맕ド𠑠match媛佞ョ셞뭥敇ゑ𠲘ぷを酴콧𡯹ォ𧻈塠쐏𧃰",
        "file.txt" => "6:392" => "...𡝜켭쭯𤃋セ𠔒𧻓゛も忇ず쭍왊섐ィ𤇿ク𢧾ホヵろヲゼ공𠄞𦸱蹀ダち뇮颰match・く럀硑・𪆺慶ビ缉𧂀쇐뗺뜜쌊皑띀趯ヲ𩿆ぞ晧ヰダ引씗うバ騧ろこ梛ヰ墙...",
        "file.txt" => "7:603" => "...むや𢠊ひ죙ぴ붜ヲツもソゎい𦐼ヂヱッ摧麮𣀞퀏マュ늫が゛蔥ョ쮡뻚裣칓땹match𥜓害ツ寓𨞡쇱𩨤디",
        "file.txt" => "8:114" => "...졬뙠섩𠤐ゞゴ𤚑눯𦸧웭𥃱쎊𢘩𢁩カ𣆐肙む忓い𦻑锕ヅゟまマプ눋뗈좠삢matchヰ痌앙\u{3098}핖渤ォる윭쳻𤸂𨪘홾跾𧥱𤝹ナ凒ミギく虿瀗ャ뜡𨾮屻た𩊹ベザ쥥...",
        "file.txt" => "9:257" => "...쬩𤁻윂\u{3099}𣮊싵艁듞𪘮ぺほど𣄴劍嬖찞ど迸っい𣚠ジィぎ쁃ょ娇𡬅ぐ𤙋ひmatch董务蓎ケ裷ヷボ荍屚𧂎괽藑ク奀ヅ풛枡だ𧆎𩥢뭺滟惼𪇂ハ𩨝瀋𤁴ペ弜襛ミ...",
        "file.txt" => "10:49" => "郊쟄𥭕さゞる겏ゆ𥫩煏ゲギ암𣃽𦾶match𧲖𥁈\u{3097}ミ𢕮𪛌𧲝ハ灐・そ𪍴踸ツ醌𠟂いス矗ぎ겳𨇿혲𦡊蕶ダてルこヶ𡿝...",
        "file.txt" => "11:481" => "...欱霱つゖ쎂몈蓤ヌ𩝄쎶𤵤べ룙𥑯ゃヘモをゾ𤿐ンげチらぷ楨띦𡅥죝ゲ쮙괜match\u{3040}ギ𩀻りツ쑷ぷもんゅモび콂𥚜ベ𦎱踑ヿヮゾ糇ポ캢턞滇쎥ぬ𤴾ア衂𦐤く...",
        "file.txt" => "12:18" => "お뒤눊蓭뇪らmatch𡫑봉い喖ト놫빢膼쬏マりむ𥵝サ묔굂𪊈ゑ첢゛켍と𢮶フ𧽧毘えゃ졏ダ휷瀂...",
    ] and format!("Grep pattern match in {} get 12 matches in 1 files.", workspace.join("file.txt").display()));
}
