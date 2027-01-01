use serde::{Deserialize, Serialize};
use std::{env, path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

const MAX_FRAME: usize = 16 * 1024;
const DEFAULT_SOCKET: &str = "/run/chetap-ops-deployer/ops.sock";

#[derive(Serialize)]
pub(crate) struct BrokerRequest {
    request_id: String,
    operation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_image_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_current_image_id: Option<String>,
}
impl BrokerRequest {
    pub fn ping() -> Self {
        Self::new("ping", None, None, None)
    }
    pub fn for_unit(op: &str, unit: &str) -> Self {
        Self::new(op, Some(unit), None, None)
    }
    pub fn verify(unit: &str, image: &str) -> Self {
        Self::new("verify", Some(unit), Some(image), None)
    }
    pub fn apply(unit: &str, target: &str, expected: &str) -> Self {
        Self::new("apply", Some(unit), Some(target), Some(expected))
    }
    fn new(op: &str, unit: Option<&str>, target: Option<&str>, expected: Option<&str>) -> Self {
        Self {
            request_id: uuid::Uuid::new_v4().to_string(),
            operation: op.to_owned(),
            release_unit: unit.map(str::to_owned),
            target_image_id: target.map(str::to_owned),
            expected_current_image_id: expected.map(str::to_owned),
        }
    }
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BrokerResponse {
    pub ok: bool,
    pub request_id: String,
    pub release_unit: Option<String>,
    pub service: Option<String>,
    pub current_image_id: Option<String>,
    pub state: Option<String>,
    pub health: Option<String>,
    pub rolled_back: Option<bool>,
    pub error_code: Option<String>,
    pub message: String,
}
pub fn socket_path() -> PathBuf {
    env::var_os("OPS_DEPLOYER_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SOCKET))
}
pub async fn call(req: BrokerRequest, duration: Duration) -> Result<BrokerResponse, String> {
    let mut stream = timeout(Duration::from_secs(5), UnixStream::connect(socket_path()))
        .await
        .map_err(|_| "broker_connect_timeout")?
        .map_err(|_| "broker_unavailable")?;
    let body = serde_json::to_vec(&req).map_err(|_| "broker_request_invalid")?;
    if body.is_empty() || body.len() > MAX_FRAME {
        return Err("broker_request_too_large".into());
    }
    timeout(Duration::from_secs(5), async {
        stream.write_all(&(body.len() as u32).to_be_bytes()).await?;
        stream.write_all(&body).await
    })
    .await
    .map_err(|_| "broker_write_timeout")?
    .map_err(|_| "broker_write_failed")?;

    let body = timeout(duration, async {
        let mut size = [0; 4];
        stream.read_exact(&mut size).await?;
        let len = u32::from_be_bytes(size) as usize;
        if len == 0 || len > MAX_FRAME {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "frame size",
            ));
        }
        let mut body = vec![0; len];
        stream.read_exact(&mut body).await?;
        Ok::<_, std::io::Error>(body)
    })
    .await
    .map_err(|_| "broker_operation_timeout")?
    .map_err(|_| "broker_response_invalid")?;

    let response: BrokerResponse =
        serde_json::from_slice(&body).map_err(|_| "broker_response_invalid")?;
    if response.request_id != req.request_id {
        return Err("broker_request_id_mismatch".into());
    }
    Ok(response)
}
pub async fn is_available() -> bool {
    call(BrokerRequest::ping(), Duration::from_secs(5))
        .await
        .is_ok_and(|r| r.ok)
}
