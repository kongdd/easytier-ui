//! Local desktop password verification. The password itself is never stored.
use ring::{
    pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    num::NonZeroU32,
    ops::{Range, RangeFrom},
    path::{Path, PathBuf},
};

// ETL1: four-byte version, 16-byte salt, 32-byte PBKDF2-HMAC-SHA256 digest.
const VERSION: &[u8] = b"ETL1";
const SALT: Range<usize> = VERSION.len()..VERSION.len() + 16;
const DIGEST: RangeFrom<usize> = SALT.end..;
const RECORD_LEN: usize = DIGEST.start + 32;
const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
const MIN_CHARS: usize = 12;

pub struct Login {
    path: PathBuf,
    verifier: Option<Verifier>,
}

impl Login {
    #[cfg(any(windows, target_os = "macos"))]
    pub fn local() -> io::Result<Self> {
        #[cfg(windows)]
        let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(target_os = "macos")]
        let dir = std::env::home_dir().map(|home| home.join("Library/Application Support"));
        let dir = dir
            .filter(|path| path.is_absolute())
            .ok_or_else(|| io::Error::other("无法定位本机登录数据目录"))?;
        Self::open(dir.join("org.course-assistant.easytier-ui").join("login"))
    }

    pub fn open(path: PathBuf) -> io::Result<Self> {
        let verifier = Verifier::read(&path)?;
        Ok(Self { path, verifier })
    }

    pub fn needs_setup(&self) -> bool {
        self.verifier.is_none()
    }

    pub fn authenticate(&mut self, password: &str, confirmation: &str) -> io::Result<()> {
        if let Some(verifier) = &self.verifier {
            return verifier.verify(password);
        }
        if password.chars().count() < MIN_CHARS || password.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("登录密码至少需要 {MIN_CHARS} 个字符，不能全为空白"),
            ));
        }
        if password != confirmation {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "两次输入的密码不一致"));
        }
        let verifier = Verifier::new(password)?;
        verifier.save(&self.path)?;
        self.verifier = Some(verifier);
        Ok(())
    }
}

struct Verifier([u8; RECORD_LEN]);

impl Verifier {
    fn new(password: &str) -> io::Result<Self> {
        let mut record = [0; RECORD_LEN];
        let (header, digest) = record.split_at_mut(DIGEST.start);
        header[..VERSION.len()].copy_from_slice(VERSION);
        let salt = &mut header[SALT];
        SystemRandom::new().fill(salt).map_err(|_| io::Error::other("无法生成登录密码盐值"))?;
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, salt, password.as_bytes(), digest);
        Ok(Self(record))
    }

    fn read(path: &Path) -> io::Result<Option<Self>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        let mut record = Vec::new();
        file.take(RECORD_LEN as u64 + 1).read_to_end(&mut record)?;
        if record.len() != RECORD_LEN || !record.starts_with(VERSION) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "本机登录记录损坏或版本不受支持",
            ));
        }
        Ok(Some(Self(record.try_into().expect("validated record length"))))
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&self.0)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|err| err.error)?;
        Ok(())
    }

    fn verify(&self, password: &str) -> io::Result<()> {
        pbkdf2::verify(
            pbkdf2::PBKDF2_HMAC_SHA256,
            ROUNDS,
            &self.0[SALT],
            password.as_bytes(),
            &self.0[DIGEST],
        )
        .map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "登录密码错误"))
    }
}

#[cfg(test)]
#[path = "../../tests/login.rs"]
mod tests;
