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

    #[allow(clippy::large_enum_variant)]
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
