use super::{Access, invalid, valid_code};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{fs, io, path::Path, time::Duration};
use ureq::{Agent, Error};
use url::{Host, Url};

pub const CONFIG_FILE: &str = "classroom-api.txt";

pub struct Client {
    base: Url,
    http: Agent,
}

impl Client {
    pub fn open(path: &Path) -> io::Result<Self> {
        let base = fs::read_to_string(path).map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => invalid("未配置课堂服务，请联系管理员"),
            _ => err,
        })?;
        Self::new(base.trim())
    }

    pub fn new(address: &str) -> io::Result<Self> {
        let base = Url::parse(address).map_err(|_| invalid("课堂服务网址无效"))?;
        let loopback = match base.host() {
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
        if !(base.scheme() == "https" || base.scheme() == "http" && loopback)
            || !base.has_host()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(invalid("课堂服务必须使用 HTTPS"));
        }
        let http = Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(true)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .into();
        Ok(Self { base, http })
    }

    pub fn list(&self, token: &str) -> io::Result<Vec<String>> {
        #[derive(serde::Deserialize)]
        struct Courses {
            courses: Vec<String>,
        }
        let result: Courses = self.request("/courses", Some(token), None)?;
        Ok(result.courses.into_iter().filter(|code| valid_code(code)).collect())
    }

    pub fn create(&self, token: &str) -> io::Result<String> {
        #[derive(serde::Deserialize)]
        struct Course {
            code: String,
        }
        let result: Course = self.request("/courses", Some(token), Some(json!({})))?;
        checked_code(&result.code)?;
        Ok(result.code)
    }

    pub fn access(&self, code: &str, token: Option<&str>) -> io::Result<Access> {
        checked_code(code)?;
        let path = if token.is_some() { "/teach" } else { "/join" };
        let access: Access = self.request(path, token, Some(json!({"code": code})))?;
        if access.code != code {
            return Err(invalid("课堂服务返回了不同的课程号"));
        }
        Ok(access)
    }

    pub fn close(&self, code: &str, token: &str) -> io::Result<()> {
        checked_code(code)?;
        let _: Value = self.request("/close", Some(token), Some(json!({"code": code})))?;
        Ok(())
    }

    fn request<T: DeserializeOwned>(
        &self,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> io::Result<T> {
        let address = format!("{}{path}", self.base.as_str().trim_end_matches('/'));
        let auth = token.map(teacher_auth).transpose()?;
        let mut response = match body {
            Some(body) => {
                let mut request = self.http.post(&address);
                if let Some(auth) = auth.as_deref() {
                    request = request.header("Authorization", auth);
                }
                request.send_json(body)
            }
            None => {
                let mut request = self.http.get(&address);
                if let Some(auth) = auth.as_deref() {
                    request = request.header("Authorization", auth);
                }
                request.call()
            }
        }
        .map_err(service_error)?;
        response.body_mut().with_config().limit(128 * 1024).read_json().map_err(service_error)
    }
}

fn checked_code(code: &str) -> io::Result<()> {
    if !valid_code(code) {
        return Err(invalid("请输入教师提供的 32 位课程号"));
    }
    Ok(())
}

fn teacher_auth(token: &str) -> io::Result<zeroize::Zeroizing<String>> {
    if token.len() < 32 || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(invalid("请输入教师令牌"));
    }
    Ok(format!("Bearer {token}").into())
}

fn service_error(error: Error) -> io::Error {
    io::Error::other(match error {
        Error::StatusCode(401 | 403) => "教师令牌无效",
        Error::StatusCode(404) => "课程不存在或已结束",
        Error::StatusCode(503) => "EasyTier Web 网关未启用 TCP 转发",
        _ => "课堂服务请求失败，请检查部署或网络",
    })
}
