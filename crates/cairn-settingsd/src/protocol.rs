//! Protocolo local versionado (`v1`) sobre socket Unix para `cairn-settingsd`.

pub const PROTOCOL_VERSION: &str = "v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    pub verb: String,
    pub arg: Option<String>,
}

impl Request {
    pub fn encode(&self) -> String {
        match &self.arg {
            Some(arg) => format!("{PROTOCOL_VERSION} {} {} {arg}\n", self.id, self.verb),
            None => format!("{PROTOCOL_VERSION} {} {}\n", self.id, self.verb),
        }
    }

    pub fn parse(line: &str) -> Result<Self, String> {
        let trimmed = line.trim();
        let mut parts = trimmed.splitn(4, ' ');
        let version = parts
            .next()
            .ok_or_else(|| String::from("petición vacía"))?;
        if version != PROTOCOL_VERSION {
            return Err(format!(
                "versión de protocolo no soportada '{version}' (esperada '{PROTOCOL_VERSION}')"
            ));
        }
        let id: u64 = parts
            .next()
            .ok_or_else(|| String::from("falta id de petición"))?
            .parse()
            .map_err(|_| String::from("id de petición inválido"))?;
        let verb = parts
            .next()
            .ok_or_else(|| String::from("falta comando"))?
            .to_owned();
        let arg = parts.next().map(|s| s.to_owned());
        Ok(Self { id, verb, arg })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Ok { id: u64, payload: String },
    Err { id: u64, code: String, message: String },
}

impl Response {
    pub fn encode(&self) -> String {
        match self {
            Self::Ok { id, payload } => format!("{PROTOCOL_VERSION} {id} ok {payload}\n"),
            Self::Err { id, code, message } => {
                format!("{PROTOCOL_VERSION} {id} err {code} {message}\n")
            }
        }
    }

    pub fn parse(line: &str) -> Result<Self, String> {
        let trimmed = line.trim();
        let mut parts = trimmed.splitn(4, ' ');
        let version = parts.next().ok_or_else(|| String::from("respuesta vacía"))?;
        if version != PROTOCOL_VERSION {
            return Err(format!("versión de respuesta inesperada: '{version}'"));
        }
        let id: u64 = parts
            .next()
            .ok_or_else(|| String::from("falta id de respuesta"))?
            .parse()
            .map_err(|_| String::from("id de respuesta inválido"))?;
        let status = parts
            .next()
            .ok_or_else(|| String::from("falta estado de respuesta"))?;
        let rest = parts.next().unwrap_or("");
        match status {
            "ok" => Ok(Self::Ok {
                id,
                payload: rest.to_owned(),
            }),
            "err" => {
                let mut err_parts = rest.splitn(2, ' ');
                let code = err_parts.next().unwrap_or("error").to_owned();
                let message = err_parts.next().unwrap_or("").to_owned();
                Ok(Self::Err { id, code, message })
            }
            other => Err(format!("estado desconocido en respuesta: '{other}'")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_v1_requests_and_responses() {
        let req = Request {
            id: 7,
            verb: String::from("audio.set_volume"),
            arg: Some(String::from("80")),
        };
        let parsed = Request::parse(&req.encode()).unwrap();
        assert_eq!(parsed, req);
        assert!(Request::parse("v2 1 status").is_err());

        let resp = Response::Err {
            id: 7,
            code: String::from("forbidden"),
            message: String::from("sin permiso"),
        };
        assert_eq!(Response::parse(&resp.encode()).unwrap(), resp);
    }
}
