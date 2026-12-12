//! Per-user desktop preferences. These never grant administrator access.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Classroom,
    Admin,
}

pub struct Startup {
    path: PathBuf,
    page: Page,
}

impl Startup {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let page = match fs::read(&path) {
            Ok(bytes) if bytes == b"admin\n" => Page::Admin,
            Ok(_) => Page::Classroom,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Page::Classroom,
            Err(err) => return Err(err),
        };
        Ok(Self { path, page })
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn set(&mut self, page: Page) -> io::Result<()> {
        let value: &[u8] = match page {
            Page::Classroom => b"classroom\n",
            Page::Admin => b"admin\n",
        };
        persist(&self.path, value)?;
        self.page = page;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Window {
    pub width: f32,
    pub height: f32,
    pub dashboard_height: Option<f32>,
    pub detailed: bool,
}

impl Default for Window {
    fn default() -> Self {
        Self { width: 960.0, height: 490.0, dashboard_height: None, detailed: true }
    }
}

impl Window {
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|window| {
                let valid = |size: f32| (1.0..=32768.0).contains(&size);
                valid(window.width)
                    && valid(window.height)
                    && window.dashboard_height.is_none_or(valid)
            })
            .unwrap_or_default()
    }

    /// Keep automatic dashboard fitting until the user chooses a different height.
    pub fn resized(&mut self, width: f32, height: f32, previous: Option<f32>, fitted: Option<f32>) {
        self.width = width;
        match fitted {
            None => self.height = height,
            Some(target)
                if previous.is_some_and(|old| old != height) && (target - height).abs() >= 1.0 =>
            {
                self.dashboard_height = Some(height);
            }
            _ => {}
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        persist(path, &serde_json::to_vec(self)?)
    }
}

fn persist(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/startup.rs"]
mod tests;
