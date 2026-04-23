use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use butter_shared::{ProjectWorkspaceEntry, SavedCodexThread, SavedProject, WorkspaceSnapshot};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistenceDocument {
    version: u32,
    projects: Vec<SavedProject>,
    threads: Vec<SavedCodexThread>,
    selected_project_id: Option<String>,
    selected_thread_id: Option<String>,
}

pub struct PersistenceService {
    path: PathBuf,
    document: Mutex<PersistenceDocument>,
}

impl PersistenceService {
    pub fn new(app_data_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&app_data_dir).with_context(|| {
            format!(
                "failed to create app data dir at {}",
                app_data_dir.display()
            )
        })?;
        let path = app_data_dir.join("workspace.json");
        let document = read_document(&path)?;
        Ok(Self {
            path,
            document: Mutex::new(document),
        })
    }

    pub fn snapshot(&self, app_server_ready: bool) -> WorkspaceSnapshot {
        let document = self.document.lock().clone();
        let mut projects = document.projects;
        projects.sort_by(|left, right| right.last_opened_at_ms.cmp(&left.last_opened_at_ms));

        let mut entries = Vec::with_capacity(projects.len());
        for project in projects {
            let mut threads = document
                .threads
                .iter()
                .filter(|thread| thread.project_id == project.id)
                .cloned()
                .collect::<Vec<_>>();
            threads.sort_by(|left, right| right.updated_at_ms.cmp(&left.updated_at_ms));
            entries.push(ProjectWorkspaceEntry { project, threads });
        }

        WorkspaceSnapshot {
            projects: entries,
            selected_project_id: document.selected_project_id,
            selected_thread_id: document.selected_thread_id,
            app_server_ready,
        }
    }

    pub fn upsert_project(&self, root: &str) -> Result<SavedProject> {
        let normalized = normalize_project_root(root)?;
        let project_name = Path::new(&normalized)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Flutter Project")
            .to_owned();
        let now = now_ms();

        let saved = {
            let mut document = self.document.lock();
            if let Some(index) = document
                .projects
                .iter()
                .position(|project| project.root == normalized)
            {
                let project_id = document.projects[index].id.clone();
                if !document.projects[index].has_custom_name {
                    document.projects[index].name = project_name;
                }
                document.projects[index].last_opened_at_ms = now;
                document.selected_project_id = Some(project_id);
                document.selected_thread_id = None;
                document.projects[index].clone()
            } else {
                let project = SavedProject {
                    id: Uuid::new_v4().to_string(),
                    name: project_name,
                    has_custom_name: false,
                    root: normalized,
                    created_at_ms: now,
                    last_opened_at_ms: now,
                };
                document.selected_project_id = Some(project.id.clone());
                document.selected_thread_id = None;
                document.projects.push(project.clone());
                project
            }
        };

        self.persist()?;
        Ok(saved)
    }

    pub fn select_project(&self, project_id: &str) -> Result<SavedProject> {
        let now = now_ms();
        let project = {
            let mut document = self.document.lock();
            let index = document
                .projects
                .iter()
                .position(|project| project.id == project_id)
                .ok_or_else(|| anyhow!("project was not found"))?;
            document.projects[index].last_opened_at_ms = now;
            document.selected_project_id = Some(document.projects[index].id.clone());
            document.selected_thread_id = None;
            document.projects[index].clone()
        };
        self.persist()?;
        Ok(project)
    }

    pub fn save_thread(
        &self,
        project_id: &str,
        provider_thread_id: &str,
        model: Option<String>,
        title: String,
        summary: Option<String>,
    ) -> Result<SavedCodexThread> {
        let now = now_ms();
        let thread = {
            let mut document = self.document.lock();
            if !document
                .projects
                .iter()
                .any(|project| project.id == project_id)
            {
                return Err(anyhow!("project was not found"));
            }

            if let Some(project) = document
                .projects
                .iter_mut()
                .find(|project| project.id == project_id)
            {
                project.last_opened_at_ms = now;
            }

            if let Some(index) = document
                .threads
                .iter()
                .position(|thread| thread.provider_thread_id == provider_thread_id)
            {
                document.threads[index].project_id = project_id.to_owned();
                document.threads[index].model = model
                    .clone()
                    .or_else(|| document.threads[index].model.clone());
                if !document.threads[index].has_custom_title {
                    document.threads[index].title = title.clone();
                }
                document.threads[index].summary = summary
                    .clone()
                    .or_else(|| document.threads[index].summary.clone());
                document.threads[index].updated_at_ms = now;
                document.selected_project_id = Some(project_id.to_owned());
                document.selected_thread_id = Some(document.threads[index].id.clone());
                document.threads[index].clone()
            } else {
                let thread = SavedCodexThread {
                    id: Uuid::new_v4().to_string(),
                    project_id: project_id.to_owned(),
                    provider_thread_id: provider_thread_id.to_owned(),
                    title,
                    has_custom_title: false,
                    summary,
                    model,
                    created_at_ms: now,
                    updated_at_ms: now,
                };
                document.selected_project_id = Some(project_id.to_owned());
                document.selected_thread_id = Some(thread.id.clone());
                document.threads.push(thread.clone());
                thread
            }
        };
        self.persist()?;
        Ok(thread)
    }

    pub fn touch_thread_preview(
        &self,
        thread_id: &str,
        title: Option<String>,
        summary: Option<String>,
    ) -> Result<SavedCodexThread> {
        let now = now_ms();
        let thread = {
            let mut document = self.document.lock();
            let index = document
                .threads
                .iter()
                .position(|thread| thread.id == thread_id)
                .ok_or_else(|| anyhow!("thread was not found"))?;
            if let Some(title) = title {
                document.threads[index].title = title;
            }
            if summary.is_some() {
                document.threads[index].summary = summary;
            }
            document.threads[index].updated_at_ms = now;
            let project_id = document.threads[index].project_id.clone();
            document.selected_project_id = Some(project_id.clone());
            document.selected_thread_id = Some(document.threads[index].id.clone());
            if let Some(project_index) = document
                .projects
                .iter()
                .position(|project| project.id == project_id)
            {
                document.projects[project_index].last_opened_at_ms = now;
            }
            document.threads[index].clone()
        };
        self.persist()?;
        Ok(thread)
    }

    pub fn rename_project(&self, project_id: &str, name: &str) -> Result<SavedProject> {
        let next_name = normalize_display_name(name, "Project")?;
        let project = {
            let mut document = self.document.lock();
            let index = document
                .projects
                .iter()
                .position(|project| project.id == project_id)
                .ok_or_else(|| anyhow!("project was not found"))?;
            document.projects[index].name = next_name;
            document.projects[index].has_custom_name = true;
            document.projects[index].clone()
        };
        self.persist()?;
        Ok(project)
    }

    pub fn rename_thread(&self, thread_id: &str, title: &str) -> Result<SavedCodexThread> {
        let next_title = normalize_display_name(title, "Thread")?;
        let thread = {
            let mut document = self.document.lock();
            let index = document
                .threads
                .iter()
                .position(|thread| thread.id == thread_id)
                .ok_or_else(|| anyhow!("thread was not found"))?;
            document.threads[index].title = next_title;
            document.threads[index].has_custom_title = true;
            document.threads[index].clone()
        };
        self.persist()?;
        Ok(thread)
    }

    pub fn rebind_thread_provider(
        &self,
        thread_id: &str,
        provider_thread_id: &str,
        model: Option<String>,
        title: Option<String>,
        summary: Option<String>,
    ) -> Result<SavedCodexThread> {
        let now = now_ms();
        let thread = {
            let mut document = self.document.lock();
            let index = document
                .threads
                .iter()
                .position(|thread| thread.id == thread_id)
                .ok_or_else(|| anyhow!("thread was not found"))?;

            document.threads[index].provider_thread_id = provider_thread_id.to_owned();
            document.threads[index].model = model.or_else(|| document.threads[index].model.clone());
            if let Some(title) = title {
                if !document.threads[index].has_custom_title {
                    document.threads[index].title = title;
                }
            }
            if summary.is_some() {
                document.threads[index].summary = summary;
            }
            document.threads[index].updated_at_ms = now;
            document.selected_project_id = Some(document.threads[index].project_id.clone());
            document.selected_thread_id = Some(document.threads[index].id.clone());
            document.threads[index].clone()
        };
        self.persist()?;
        Ok(thread)
    }

    pub fn delete_project(&self, project_id: &str) -> Result<()> {
        {
            let mut document = self.document.lock();
            let Some(index) = document
                .projects
                .iter()
                .position(|project| project.id == project_id)
            else {
                return Err(anyhow!("project was not found"));
            };

            document.projects.remove(index);
            document
                .threads
                .retain(|thread| thread.project_id != project_id);

            if document.selected_project_id.as_deref() == Some(project_id) {
                document.selected_project_id = document
                    .projects
                    .iter()
                    .max_by_key(|project| project.last_opened_at_ms)
                    .map(|project| project.id.clone());
            }

            if document
                .selected_thread_id
                .as_ref()
                .is_some_and(|selected_thread_id| {
                    !document
                        .threads
                        .iter()
                        .any(|thread| thread.id == *selected_thread_id)
                })
            {
                document.selected_thread_id = None;
            }
        }

        self.persist()
    }

    pub fn delete_thread(&self, thread_id: &str) -> Result<()> {
        {
            let mut document = self.document.lock();
            let Some(index) = document
                .threads
                .iter()
                .position(|thread| thread.id == thread_id)
            else {
                return Err(anyhow!("thread was not found"));
            };

            document.threads.remove(index);
            if document.selected_thread_id.as_deref() == Some(thread_id) {
                document.selected_thread_id = None;
            }
        }

        self.persist()
    }

    pub fn thread_by_id(&self, thread_id: &str) -> Option<SavedCodexThread> {
        self.document
            .lock()
            .threads
            .iter()
            .find(|thread| thread.id == thread_id)
            .cloned()
    }

    pub fn project_by_id(&self, project_id: &str) -> Option<SavedProject> {
        self.document
            .lock()
            .projects
            .iter()
            .find(|project| project.id == project_id)
            .cloned()
    }

    fn persist(&self) -> Result<()> {
        let document = self.document.lock().clone();
        write_document(&self.path, &document)
    }
}

fn read_document(path: &Path) -> Result<PersistenceDocument> {
    if !path.exists() {
        return Ok(PersistenceDocument {
            version: 1,
            ..PersistenceDocument::default()
        });
    }

    let text =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    let mut document = serde_json::from_str::<PersistenceDocument>(&text)
        .with_context(|| format!("failed to parse {}", path.display()))?;
    if document.version == 0 {
        document.version = 1;
    }
    Ok(document)
}

fn write_document(path: &Path, document: &PersistenceDocument) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let temp_path = path.with_extension(format!("{}.tmp", std::process::id()));
    let text = serde_json::to_string_pretty(document)?;
    fs::write(&temp_path, format!("{text}\n"))
        .with_context(|| format!("failed to write {}", temp_path.display()))?;
    fs::rename(&temp_path, path)
        .with_context(|| format!("failed to replace {}", path.display()))?;
    Ok(())
}

fn normalize_project_root(root: &str) -> Result<String> {
    let path = PathBuf::from(root.trim());
    if !path.is_absolute() {
        return Err(anyhow!("project path must be absolute"));
    }
    let canonical = path
        .canonicalize()
        .with_context(|| format!("failed to resolve project path {}", path.display()))?;
    Ok(canonical.to_string_lossy().into_owned())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn normalize_display_name(value: &str, kind: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("{kind} name cannot be empty"));
    }
    Ok(trimmed.to_owned())
}
