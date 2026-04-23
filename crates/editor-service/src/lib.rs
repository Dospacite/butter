use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, Result, anyhow};
use butter_shared::{CommandOutput, FileEntry, GitOverview};
use parking_lot::Mutex;
use tokio::process::{Child, Command};
use walkdir::WalkDir;

#[derive(Default)]
pub struct EditorService {
    dart_lsp: Mutex<Option<Child>>,
}

impl EditorService {
    pub fn list_files(&self, root: String) -> Result<Vec<FileEntry>> {
        let root = PathBuf::from(root)
            .canonicalize()
            .context("failed to resolve project root")?;
        let mut entries = Vec::new();

        for entry in WalkDir::new(&root)
            .max_depth(8)
            .into_iter()
            .filter_entry(keep_entry)
        {
            let entry = entry.context("failed to walk project tree")?;
            if entry.path() == root {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(&root)
                .context("failed to strip project root")?;
            entries.push(FileEntry {
                path: relative.to_string_lossy().replace('\\', "/"),
                name: entry.file_name().to_string_lossy().to_string(),
                is_dir: entry.file_type().is_dir(),
            });
        }

        entries.sort_by(|a, b| (!a.is_dir, &a.path).cmp(&(!b.is_dir, &b.path)));
        Ok(entries)
    }

    pub async fn read_file(&self, root: String, path: String) -> Result<String> {
        let path = safe_join(&root, &path)?;
        tokio::fs::read_to_string(path)
            .await
            .context("failed to read file")
    }

    pub async fn save_file(&self, root: String, path: String, content: String) -> Result<()> {
        let path = safe_join(&root, &path)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .context("failed to create parent directory")?;
        }
        tokio::fs::write(path, content)
            .await
            .context("failed to save file")
    }

    pub async fn start_dart_lsp(&self, root: String) -> Result<()> {
        self.stop_dart_lsp().await?;
        let child = Command::new("dart")
            .arg("language-server")
            .arg("--protocol=lsp")
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("failed to start Dart language server")?;
        *self.dart_lsp.lock() = Some(child);
        Ok(())
    }

    pub async fn stop_dart_lsp(&self) -> Result<()> {
        let child = self.dart_lsp.lock().take();
        if let Some(mut child) = child {
            let _ = child.kill().await;
        }
        Ok(())
    }

    pub async fn git_overview(&self, root: String) -> Result<GitOverview> {
        let root = PathBuf::from(root)
            .canonicalize()
            .context("failed to resolve project root")?;
        let git_available = command_available("git", &root).await;
        let github_available = command_available("gh", &root).await;
        if !git_available {
            return Ok(GitOverview {
                git_available: false,
                github_available,
                is_repo: false,
                current_branch: None,
                branches: Vec::new(),
                has_changes: false,
                has_remote_origin: false,
            });
        }

        if !is_git_repository(&root).await? {
            return Ok(GitOverview {
                git_available: true,
                github_available,
                is_repo: false,
                current_branch: None,
                branches: Vec::new(),
                has_changes: false,
                has_remote_origin: false,
            });
        }

        let current_branch_output = run_process("git", ["branch", "--show-current"], &root).await?;
        let current_branch = trim_stdout(&current_branch_output.stdout);
        let branches_output =
            run_process("git", ["branch", "--format=%(refname:short)"], &root).await?;
        let mut branches = branches_output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|branch| !branch.is_empty())
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();
        if let Some(current_branch) = &current_branch {
            if !branches.iter().any(|branch| branch == current_branch) {
                branches.insert(0, current_branch.clone());
            }
        }
        let status_output = run_process("git", ["status", "--porcelain"], &root).await?;
        let has_remote_origin =
            run_process("git", ["remote", "get-url", "origin"], &root).await.is_ok();

        Ok(GitOverview {
            git_available: true,
            github_available,
            is_repo: true,
            current_branch,
            branches,
            has_changes: !status_output.stdout.trim().is_empty(),
            has_remote_origin,
        })
    }

    pub async fn git_switch_branch(&self, root: String, branch: String) -> Result<CommandOutput> {
        let root = PathBuf::from(root)
            .canonicalize()
            .context("failed to resolve project root")?;
        if branch.trim().is_empty() {
            return Err(anyhow!("branch name must not be empty"));
        }
        run_process("git", ["switch", branch.as_str()], &root).await
    }

    pub async fn git_init(&self, root: String) -> Result<CommandOutput> {
        let root = PathBuf::from(root)
            .canonicalize()
            .context("failed to resolve project root")?;
        match run_process("git", ["init", "-b", "main"], &root).await {
            Ok(output) => Ok(output),
            Err(_) => run_process("git", ["init"], &root).await,
        }
    }

    pub async fn git_commit_all(
        &self,
        root: String,
        message: String,
    ) -> Result<CommandOutput> {
        let root = PathBuf::from(root)
            .canonicalize()
            .context("failed to resolve project root")?;
        if message.trim().is_empty() {
            return Err(anyhow!("commit message must not be empty"));
        }
        let add_output = run_process("git", ["add", "-A"], &root).await?;
        let commit_output = run_process("git", ["commit", "-m", message.as_str()], &root).await?;
        Ok(combine_outputs(add_output, commit_output))
    }

    pub async fn git_push(&self, root: String) -> Result<CommandOutput> {
        let root = PathBuf::from(root)
            .canonicalize()
            .context("failed to resolve project root")?;
        let current_branch_output = run_process("git", ["branch", "--show-current"], &root).await?;
        let current_branch = trim_stdout(&current_branch_output.stdout);
        let upstream_exists = run_process(
            "git",
            ["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
            &root,
        )
        .await
        .is_ok();
        if upstream_exists {
            return run_process("git", ["push"], &root).await;
        }
        if let Some(current_branch) = current_branch {
            if run_process("git", ["remote", "get-url", "origin"], &root)
                .await
                .is_ok()
            {
                return run_process(
                    "git",
                    ["push", "-u", "origin", current_branch.as_str()],
                    &root,
                )
                .await;
            }
        }
        run_process("git", ["push"], &root).await
    }

    pub async fn github_publish(
        &self,
        root: String,
        repo_name: String,
        private: bool,
    ) -> Result<CommandOutput> {
        let root = PathBuf::from(root)
            .canonicalize()
            .context("failed to resolve project root")?;
        if repo_name.trim().is_empty() {
            return Err(anyhow!("repository name must not be empty"));
        }
        let visibility = if private { "--private" } else { "--public" };
        run_process(
            "gh",
            [
                "repo",
                "create",
                repo_name.trim(),
                visibility,
                "--source=.",
                "--remote=origin",
                "--push",
            ],
            &root,
        )
        .await
    }
}

fn keep_entry(entry: &walkdir::DirEntry) -> bool {
    let name = entry.file_name().to_string_lossy();
    !matches!(
        name.as_ref(),
        ".git" | ".dart_tool" | "build" | ".idea" | ".vscode" | "node_modules"
    )
}

fn safe_join(root: &str, relative: &str) -> Result<PathBuf> {
    if Path::new(relative).is_absolute() || relative.contains("..") {
        return Err(anyhow!("file path must be relative to the project"));
    }
    Ok(PathBuf::from(root).join(relative))
}

async fn command_available(program: &str, cwd: &Path) -> bool {
    Command::new(program)
        .arg("--version")
        .current_dir(cwd)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map(|status| status.success())
        .unwrap_or(false)
}

async fn is_git_repository(root: &Path) -> Result<bool> {
    let output = run_process("git", ["rev-parse", "--is-inside-work-tree"], root).await;
    match output {
        Ok(output) => Ok(output.stdout.trim() == "true"),
        Err(error) => {
            if error.to_string().to_ascii_lowercase().contains("not a git repository") {
                Ok(false)
            } else {
                Err(error)
            }
        }
    }
}

async fn run_process<const N: usize>(
    program: &str,
    args: [&str; N],
    cwd: &Path,
) -> Result<CommandOutput> {
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .await
        .with_context(|| format!("failed to run {program}"))?;
    let command_line = format!(
        "{} {}",
        program,
        args.iter()
            .map(|arg| shell_escape(arg))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let result = CommandOutput {
        success: output.status.success(),
        command_line,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        exit_code: output.status.code(),
    };
    if result.success {
        Ok(result)
    } else {
        Err(anyhow!(
            "{}",
            if result.stderr.trim().is_empty() {
                result.stdout.trim().to_owned()
            } else {
                result.stderr.trim().to_owned()
            }
        ))
    }
}

fn combine_outputs(left: CommandOutput, right: CommandOutput) -> CommandOutput {
    CommandOutput {
        success: left.success && right.success,
        command_line: format!("{}\n{}", left.command_line, right.command_line),
        stdout: [left.stdout, right.stdout]
            .into_iter()
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        stderr: [left.stderr, right.stderr]
            .into_iter()
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        exit_code: right.exit_code.or(left.exit_code),
    }
}

fn trim_stdout(stdout: &str) -> Option<String> {
    let text = stdout.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn shell_escape(arg: &str) -> String {
    if arg.chars().all(|char| char.is_ascii_alphanumeric() || "-_./=@".contains(char)) {
        arg.to_owned()
    } else {
        format!("{arg:?}")
    }
}
