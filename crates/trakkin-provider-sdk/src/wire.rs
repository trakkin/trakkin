pub const FILE_DESCRIPTOR_SET: &[u8] = tonic::include_file_descriptor_set!("trakkin_provider");

pub mod trakkin {
    pub mod bootstrap {
        pub mod v1 {
            tonic::include_proto!("trakkin.bootstrap.v1");
        }
    }

    pub mod common {
        pub mod v1 {
            tonic::include_proto!("trakkin.common.v1");
        }
    }

    pub mod control {
        pub mod v1 {
            tonic::include_proto!("trakkin.control.v1");
        }
    }

    pub mod library {
        pub mod v1 {
            tonic::include_proto!("trakkin.library.v1");
        }
    }
}

// Every response carries either a result or a failure.
macro_rules! respond {
    ($response:ident, $module:ident, $result:expr) => {{
        use $module::Outcome;
        let outcome = match $result {
            Ok(value) => Outcome::Result(value),
            Err(failure) => Outcome::Failure(failure.into()),
        };
        Ok(tonic::Response::new($response {
            outcome: Some(outcome),
        }))
    }};
}

macro_rules! call {
    ($client:expr, $method:ident, $module:ident, $message:expr) => {{
        use $module::Outcome;
        let mut request = tonic::Request::new($message);
        $client.token.apply(&mut request);
        request.set_timeout($client.timeout);
        let response = $client.client.$method(request).await?.into_inner();
        match response.outcome {
            Some(Outcome::Result(value)) => Ok(value),
            Some(Outcome::Failure(failure)) => Err($crate::ClientError::Provider(
                $crate::Failure::try_from(failure)?,
            )),
            None => Err($crate::ClientError::Transport(tonic::Status::data_loss(
                "the response has no outcome",
            ))),
        }
    }};
}

pub(crate) use {call, respond};
