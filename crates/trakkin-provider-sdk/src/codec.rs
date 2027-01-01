use tonic::{Response, Status};

use crate::{
    common::{self, Failure, ValidationError},
    wire::trakkin::common::v1 as wire,
};

pub(crate) type RpcResult<T> = Result<Response<T>, Status>;

/// A type of this crate and the message that carries it.
pub(crate) trait Wire: Sized {
    type Proto;

    fn into_wire(self) -> Self::Proto;

    fn from_wire(value: Self::Proto) -> Result<Self, ValidationError>;
}

/// A response that carries either its payload or the provider's failure.
pub(crate) trait Outcome: Sized {
    type Payload;

    fn pack(result: Result<Self::Payload, wire::Failure>) -> Self;

    fn split(self) -> Option<Result<Self::Payload, wire::Failure>>;

    fn unpack(self) -> Result<common::Result<Self::Payload>, ValidationError> {
        match self.split().ok_or(ValidationError::Missing("outcome"))? {
            Ok(payload) => Ok(Ok(payload)),
            Err(failure) => Ok(Err(Failure::from_wire(failure)?)),
        }
    }
}

pub(crate) fn respond<R: Outcome>(result: common::Result<R::Payload>) -> RpcResult<R> {
    Ok(Response::new(R::pack(result.map_err(Wire::into_wire))))
}

pub(crate) fn required<T: Wire>(value: Option<T::Proto>) -> Result<T, ValidationError> {
    T::from_wire(value.ok_or_else(missing)?)
}

pub(crate) fn missing() -> ValidationError {
    ValidationError::Missing("protocol field")
}

pub(crate) fn encode_many<T: Wire>(values: Vec<T>) -> Vec<T::Proto> {
    values.into_iter().map(T::into_wire).collect()
}

pub(crate) fn decode_many<T: Wire>(values: Vec<T::Proto>) -> Result<Vec<T>, ValidationError> {
    values.into_iter().map(T::from_wire).collect()
}

macro_rules! encode {
    (same, $value:expr) => {
        $value
    };
    (scalar, $value:expr) => {
        $crate::codec::Wire::into_wire($value)
    };
    (message, $value:expr) => {
        Some($crate::codec::Wire::into_wire($value))
    };
    (optional, $value:expr) => {
        $value.map($crate::codec::Wire::into_wire)
    };
    (many, $value:expr) => {
        $crate::codec::encode_many($value)
    };
    (map, $value:expr) => {
        $value
            .into_iter()
            .map(|(key, value)| (key, $crate::codec::Wire::into_wire(value)))
            .collect()
    };
    (timestamp, $value:expr) => {
        Some($crate::common::time::timestamp($value))
    };
    (optional_timestamp, $value:expr) => {
        $value.map($crate::common::time::timestamp)
    };
}

macro_rules! decode {
    (same, $value:expr) => {
        $value
    };
    (scalar, $value:expr) => {
        $crate::codec::Wire::from_wire($value)?
    };
    (message, $value:expr) => {
        $crate::codec::required($value)?
    };
    (optional, $value:expr) => {
        $value.map($crate::codec::Wire::from_wire).transpose()?
    };
    (many, $value:expr) => {
        $crate::codec::decode_many($value)?
    };
    (map, $value:expr) => {
        $value
            .into_iter()
            .map(|(key, value)| Ok((key, $crate::codec::Wire::from_wire(value)?)))
            .collect::<std::result::Result<_, $crate::common::ValidationError>>()?
    };
    (timestamp, $value:expr) => {
        $crate::common::time::timestamp_milliseconds($value.ok_or_else($crate::codec::missing)?)?
    };
    (optional_timestamp, $value:expr) => {
        $value
            .map($crate::common::time::timestamp_milliseconds)
            .transpose()?
    };
}

/// Declares a struct and how each field travels: `name: Type => kind`, or `=> kind as other` if
/// the message calls the field something else.
macro_rules! model {
    (
        $proto:path;
        $(#[$attr:meta])*
        pub struct $name:ident {
            $(
                $(#[$field_attr:meta])*
                pub $field:ident: $ty:ty => $kind:ident $(as $wire:ident)?,
            )*
        }
    ) => {
        $(#[$attr])*
        #[derive(Clone, Eq, PartialEq)]
        pub struct $name {
            $(
                $(#[$field_attr])*
                pub $field: $ty,
            )*
        }

        $crate::codec::model!(@fields $name, $proto, []; $($field: $kind $(as $wire)?,)*);
    };
    (
        @fields $name:ident, $proto:path, [$($done:tt)*];
        $field:ident: $kind:ident, $($rest:tt)*
    ) => {
        $crate::codec::model!(
            @fields $name, $proto, [$($done)* $field: $kind as $field,]; $($rest)*
        );
    };
    (
        @fields $name:ident, $proto:path, [$($done:tt)*];
        $field:ident: $kind:ident as $wire:ident, $($rest:tt)*
    ) => {
        $crate::codec::model!(
            @fields $name, $proto, [$($done)* $field: $kind as $wire,]; $($rest)*
        );
    };
    (@fields $name:ident, $proto:path, [$($field:ident: $kind:ident as $wire:ident,)*];) => {
        impl $crate::codec::Wire for $name {
            type Proto = $proto;

            fn into_wire(self) -> Self::Proto {
                Self::Proto {
                    $($wire: $crate::codec::encode!($kind, self.$field),)*
                }
            }

            fn from_wire(
                value: Self::Proto,
            ) -> std::result::Result<Self, $crate::common::ValidationError> {
                Ok(Self {
                    $($field: $crate::codec::decode!($kind, value.$wire),)*
                })
            }
        }
    };
}

macro_rules! protocol_enum {
    (
        $wire:path;
        $(#[$attr:meta])*
        pub enum $name:ident {
            $($variant:ident),* $(,)?
        }
    ) => {
        $(#[$attr])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $name {
            $($variant,)*
        }

        impl $crate::codec::Wire for $name {
            type Proto = i32;

            fn into_wire(self) -> i32 {
                match self {
                    $(Self::$variant => <$wire>::$variant as i32,)*
                }
            }

            fn from_wire(
                value: i32,
            ) -> std::result::Result<Self, $crate::common::ValidationError> {
                match <$wire>::try_from(value) {
                    $(Ok(<$wire>::$variant) => Ok(Self::$variant),)*
                    _ => Err($crate::common::ValidationError::Invalid(stringify!($name))),
                }
            }
        }
    };
}

macro_rules! identity {
    ($($ty:ty),* $(,)?) => {
        $(
            impl $crate::codec::Wire for $ty {
                type Proto = Self;

                fn into_wire(self) -> Self {
                    self
                }

                fn from_wire(
                    value: Self,
                ) -> std::result::Result<Self, $crate::common::ValidationError> {
                    Ok(value)
                }
            }
        )*
    };
}

macro_rules! outcomes {
    ($($wire:ident::{$response:ident, $module:ident} => $payload:ty;)*) => {
        $(
            impl $crate::codec::Outcome for $wire::$response {
                type Payload = $payload;

                fn pack(
                    result: std::result::Result<
                        Self::Payload,
                        $crate::wire::trakkin::common::v1::Failure,
                    >,
                ) -> Self {
                    let outcome = match result {
                        Ok(payload) => $wire::$module::Outcome::Result(payload),
                        Err(failure) => $wire::$module::Outcome::Failure(failure),
                    };
                    Self {
                        outcome: Some(outcome),
                    }
                }

                fn split(
                    self,
                ) -> Option<
                    std::result::Result<
                        Self::Payload,
                        $crate::wire::trakkin::common::v1::Failure,
                    >,
                > {
                    Some(match self.outcome? {
                        $wire::$module::Outcome::Result(payload) => Ok(payload),
                        $wire::$module::Outcome::Failure(failure) => Err(failure),
                    })
                }
            }
        )*
    };
}

pub(crate) use {decode, encode, identity, model, outcomes, protocol_enum};
