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

// Four-byte mode, 16-byte salt, 32-byte PBKDF2-HMAC-SHA256 digest.
const REQUIRED: &[u8] = b"ETL1";
const OPTIONAL: &[u8] = b"ETL0";
const SALT: Range<usize> = REQUIRED.len()..REQUIRED.len() + 16;
const DIGEST: RangeFrom<usize> = SALT.end..;
const RECORD_LEN: usize = DIGEST.start + 32;
const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
const MIN_CHARS: usize = 4;

pub struct Login {
    path: PathBuf,
    mode: Mode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Setup,
    Required,
    Optional,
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
        let mode = Verifier::read(&path)?.map_or(Mode::Setup, |record| record.mode());
        Ok(Self { path, mode })
    }

    pub fn needs_setup(&self) -> bool {
        self.mode == Mode::Setup
    }

    pub fn password_required(&self) -> bool {
        self.mode != Mode::Optional
    }

    pub fn authenticate(&mut self, password: &str, confirmation: &str) -> io::Result<()> {
        if !self.needs_setup() {
            return self.verifier()?.verify(password);
        }
        validate_password(password, confirmation)?;
        Verifier::new(password, Mode::Required)?
            .write_temp(&self.path)?
            .persist_noclobber(&self.path)?;
        self.mode = Mode::Required;
        Ok(())
    }

    pub fn change_password(&self, current: &str, new: &str, confirmation: &str) -> io::Result<()> {
        validate_password(new, confirmation)?;
        self.update_verifier(current, |record| Verifier::new(new, record.mode()))
    }

    pub fn set_password_required(&mut self, required: bool, password: &str) -> io::Result<()> {
        let mode = if required { Mode::Required } else { Mode::Optional };
        self.update_verifier(password, |mut record| {
            record.set_mode(mode);
            Ok(record)
        })?;
        self.mode = mode;
        Ok(())
    }

    fn update_verifier(
        &self,
        password: &str,
        update: impl FnOnce(Verifier) -> io::Result<Verifier>,
    ) -> io::Result<()> {
        // The record is replaced by rename, so lock a stable sibling instead.
        let mut lock_path = self.path.as_os_str().to_os_string();
        lock_path.push(".lock");
        let lock = File::options().write(true).create(true).truncate(false).open(lock_path)?;
        lock.lock()?;
        let record = self.verifier()?;
        record.verify(password)?;
        update(record)?.write_temp(&self.path)?.persist(&self.path)?;
        Ok(())
    }

    fn verifier(&self) -> io::Result<Verifier> {
        Verifier::read(&self.path)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "未找到本机登录记录"))
    }
}

fn validate_password(password: &str, confirmation: &str) -> io::Result<()> {
    if password.chars().count() < MIN_CHARS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("登录密码至少需要 {MIN_CHARS} 个字符"),
        ));
    }
    if password != confirmation {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "两次输入的密码不一致"));
    }
    Ok(())
}

struct Verifier([u8; RECORD_LEN]);

impl Verifier {
    fn new(password: &str, mode: Mode) -> io::Result<Self> {
        let mut record = Self([0; RECORD_LEN]);
        record.set_mode(mode);
        let (header, digest) = record.0.split_at_mut(DIGEST.start);
        let salt = &mut header[SALT];
        SystemRandom::new().fill(salt).map_err(|_| io::Error::other("无法生成登录密码盐值"))?;
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, salt, password.as_bytes(), digest);
        Ok(record)
    }

    fn mode(&self) -> Mode {
        if self.0.starts_with(OPTIONAL) { Mode::Optional } else { Mode::Required }
    }

    fn set_mode(&mut self, mode: Mode) {
        let prefix = if mode == Mode::Optional { OPTIONAL } else { REQUIRED };
        self.0[..SALT.start].copy_from_slice(prefix);
    }

    fn read(path: &Path) -> io::Result<Option<Self>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        let mut record = Vec::new();
        file.take(RECORD_LEN as u64 + 1).read_to_end(&mut record)?;
        if record.len() != RECORD_LEN
            || !(record.starts_with(REQUIRED) || record.starts_with(OPTIONAL))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "本机登录记录损坏或版本不受支持",
            ));
        }
        Ok(Some(Self(record.try_into().expect("validated record length"))))
    }

    fn write_temp(&self, path: &Path) -> io::Result<tempfile::NamedTempFile> {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&self.0)?;
        file.as_file().sync_all()?;
        Ok(file)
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
