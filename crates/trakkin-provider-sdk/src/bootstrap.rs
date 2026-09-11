pub use crate::wire::trakkin::bootstrap::v1::{LaunchRequest, ReadyMessage};

use std::{
    io::{self, BufRead, Write},
    net::SocketAddr,
};

use crate::runtime::{InvalidLaunchToken, LaunchToken};

pub const BOOTSTRAP_VERSION: u32 = 1;
pub const MAXIMUM_BOOTSTRAP_MESSAGE_BYTES: u64 = 16 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum LaunchMessageError {
    #[error("provider bootstrap I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("invalid provider bootstrap JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("provider bootstrap message is missing")]
    MissingMessage,
    #[error("provider bootstrap message exceeds 16 KiB")]
    MessageTooLarge,
    #[error("unsupported provider bootstrap version {0}")]
    UnsupportedVersion(u32),
    #[error("provider process instance ID is missing")]
    MissingProcessInstanceId,
    #[error("provider launch token is missing")]
    MissingLaunchToken,
    #[error("provider bind address is invalid: {0}")]
    InvalidBindAddress(std::net::AddrParseError),
    #[error("provider bind address must be loopback")]
    NonLoopbackAddress,
    #[error("provider ready address must have a nonzero port")]
    NonListeningAddress,
    #[error("provider ready process instance does not match its launch")]
    ProcessInstanceMismatch,
    #[error("provider ready token does not match its launch")]
    LaunchTokenMismatch,
    #[error(transparent)]
    InvalidToken(#[from] InvalidLaunchToken),
}

impl LaunchRequest {
    pub fn validate(&self) -> Result<SocketAddr, LaunchMessageError> {
        validate_identity(
            self.bootstrap_version,
            &self.process_instance_id,
            &self.launch_token,
        )?;
        loopback_address(&self.bind_address)
    }
}

impl ReadyMessage {
    pub fn validate(&self) -> Result<SocketAddr, LaunchMessageError> {
        validate_identity(
            self.bootstrap_version,
            &self.process_instance_id,
            &self.launch_token,
        )?;
        let address = loopback_address(&self.address)?;
        if address.port() == 0 {
            return Err(LaunchMessageError::NonListeningAddress);
        }
        Ok(address)
    }

    pub fn validate_for(&self, launch: &LaunchRequest) -> Result<SocketAddr, LaunchMessageError> {
        launch.validate()?;
        let address = self.validate()?;
        if self.process_instance_id != launch.process_instance_id {
            return Err(LaunchMessageError::ProcessInstanceMismatch);
        }
        if self.launch_token != launch.launch_token {
            return Err(LaunchMessageError::LaunchTokenMismatch);
        }
        Ok(address)
    }
}

pub fn read_launch_request(reader: impl BufRead) -> Result<LaunchRequest, LaunchMessageError> {
    let mut line = String::new();
    if reader
        .take(MAXIMUM_BOOTSTRAP_MESSAGE_BYTES + 1)
        .read_line(&mut line)?
        == 0
    {
        return Err(LaunchMessageError::MissingMessage);
    }
    check_message_size(line.len())?;
    let launch = serde_json::from_str::<LaunchRequest>(&line)?;
    launch.validate()?;
    Ok(launch)
}

pub fn parse_ready_message(
    bytes: &[u8],
    launch: &LaunchRequest,
) -> Result<(ReadyMessage, SocketAddr), LaunchMessageError> {
    check_message_size(bytes.len())?;
    let ready: ReadyMessage = serde_json::from_slice(bytes)?;
    let address = ready.validate_for(launch)?;
    Ok((ready, address))
}

pub fn write_ready_message(
    mut writer: impl Write,
    message: &ReadyMessage,
) -> Result<(), LaunchMessageError> {
    message.validate()?;
    let mut encoded = serde_json::to_vec(message)?;
    encoded.push(b'\n');
    check_message_size(encoded.len())?;
    writer.write_all(&encoded)?;
    writer.flush()?;
    Ok(())
}

fn check_message_size(bytes: usize) -> Result<(), LaunchMessageError> {
    if bytes as u64 > MAXIMUM_BOOTSTRAP_MESSAGE_BYTES {
        return Err(LaunchMessageError::MessageTooLarge);
    }
    Ok(())
}

fn validate_identity(version: u32, process: &str, token: &str) -> Result<(), LaunchMessageError> {
    if version != BOOTSTRAP_VERSION {
        return Err(LaunchMessageError::UnsupportedVersion(version));
    }
    if process.is_empty() {
        return Err(LaunchMessageError::MissingProcessInstanceId);
    }
    if token.is_empty() {
        return Err(LaunchMessageError::MissingLaunchToken);
    }
    LaunchToken::new(token)?;
    Ok(())
}

fn loopback_address(address: &str) -> Result<SocketAddr, LaunchMessageError> {
    let address = address
        .parse::<SocketAddr>()
        .map_err(LaunchMessageError::InvalidBindAddress)?;
    if !address.ip().is_loopback() {
        return Err(LaunchMessageError::NonLoopbackAddress);
    }
    Ok(address)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{
        BOOTSTRAP_VERSION, LaunchRequest, ReadyMessage, read_launch_request, write_ready_message,
    };

    fn launch() -> LaunchRequest {
        LaunchRequest {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id: "process-1".to_owned(),
            bind_address: "127.0.0.1:0".to_owned(),
            launch_token: "secret-token".to_owned(),
        }
    }

    #[test]
    fn bootstrap_round_trip_is_versioned_and_loopback_only() {
        let launch = launch();
        let encoded = serde_json::to_string(&launch).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&encoded).unwrap(),
            serde_json::json!({
                "bootstrapVersion": BOOTSTRAP_VERSION,
                "processInstanceId": "process-1",
                "bindAddress": "127.0.0.1:0",
                "launchToken": "secret-token"
            })
        );
        let encoded = format!("{encoded}\n");
        assert_eq!(read_launch_request(Cursor::new(encoded)).unwrap(), launch);

        let ready = ReadyMessage {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id: "process-1".to_owned(),
            address: "127.0.0.1:1234".to_owned(),
            launch_token: "secret-token".to_owned(),
        };
        let mut output = Vec::new();
        write_ready_message(&mut output, &ready).unwrap();
        assert_eq!(
            serde_json::from_slice::<ReadyMessage>(&output).unwrap(),
            ready
        );

        let mut invalid = launch;
        invalid.bind_address = "0.0.0.0:0".to_owned();
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn launch_and_readiness_reject_noncurrent_bootstrap_versions() {
        let launch = launch();
        for version in [0, BOOTSTRAP_VERSION + 1] {
            let wrong_launch = LaunchRequest {
                bootstrap_version: version,
                ..launch.clone()
            };
            let launch_json = serde_json::to_vec(&wrong_launch).unwrap();
            assert!(matches!(
                read_launch_request(Cursor::new(launch_json)),
                Err(super::LaunchMessageError::UnsupportedVersion(found)) if found == version
            ));
            let wrong_ready = ReadyMessage {
                bootstrap_version: version,
                process_instance_id: launch.process_instance_id.clone(),
                address: "127.0.0.1:1234".into(),
                launch_token: launch.launch_token.clone(),
            };
            let ready_json = serde_json::to_vec(&wrong_ready).unwrap();
            assert!(matches!(
                super::parse_ready_message(&ready_json, &launch),
                Err(super::LaunchMessageError::UnsupportedVersion(found)) if found == version
            ));
        }
    }

    #[test]
    fn bootstrap_is_bounded_and_readiness_binds_the_launch() {
        let launch = launch();
        let mut ready = ReadyMessage {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id: launch.process_instance_id.clone(),
            address: "127.0.0.1:1234".into(),
            launch_token: launch.launch_token.clone(),
        };
        super::parse_ready_message(&serde_json::to_vec(&ready).unwrap(), &launch).unwrap();
        ready.process_instance_id = "another-process".into();
        assert!(ready.validate_for(&launch).is_err());
        ready.process_instance_id = launch.process_instance_id.clone();
        ready.launch_token = "another-token".into();
        assert!(ready.validate_for(&launch).is_err());
        ready.launch_token = launch.launch_token.clone();
        for address in ["127.0.0.1:0", "0.0.0.0:1234", "not-an-address"] {
            ready.address = address.into();
            assert!(ready.validate_for(&launch).is_err());
        }
        let oversized = vec![b' '; super::MAXIMUM_BOOTSTRAP_MESSAGE_BYTES as usize + 1];
        assert!(matches!(
            read_launch_request(Cursor::new(&oversized)),
            Err(super::LaunchMessageError::MessageTooLarge)
        ));
        assert!(matches!(
            super::parse_ready_message(&oversized, &launch),
            Err(super::LaunchMessageError::MessageTooLarge)
        ));
        ready.address = "127.0.0.1:1234".into();
        ready.process_instance_id = "x".repeat(super::MAXIMUM_BOOTSTRAP_MESSAGE_BYTES as usize);
        let mut output = Vec::new();
        assert!(write_ready_message(&mut output, &ready).is_err());
        assert!(output.is_empty());
    }
}
