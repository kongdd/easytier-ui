//! Per-user start page preference. This never grants administrator access.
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
        let dir =
            self.path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(match page {
            Page::Classroom => b"classroom\n",
            Page::Admin => b"admin\n",
        })?;
        file.persist(&self.path)?;
        self.page = page;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/startup.rs"]
mod tests;
