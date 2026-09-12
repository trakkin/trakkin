use crate::common::Failure;

pub(crate) trait Wire: Sized {
    type Proto;

    fn into_wire(self) -> Self::Proto;

    fn from_wire(value: Self::Proto) -> Result<Self, Failure>;
}

pub(crate) fn missing() -> Failure {
    Failure::invalid("missing or unknown protocol field")
}

pub(crate) fn required<T: Wire>(value: Option<T::Proto>) -> Result<T, Failure> {
    T::from_wire(value.ok_or_else(missing)?)
}

pub(crate) fn collect<T: Wire>(values: Vec<T::Proto>) -> Result<Vec<T>, Failure> {
    values.into_iter().map(T::from_wire).collect()
}

macro_rules! encode {
    (same,$v:expr) => {
        $v
    };
    (scalar,$v:expr) => {
        $crate::codec::Wire::into_wire($v)
    };
    (message,$v:expr) => {
        Some($crate::codec::Wire::into_wire($v))
    };
    (optional,$v:expr) => {
        $v.map($crate::codec::Wire::into_wire)
    };
    (many,$v:expr) => {
        $v.into_iter().map($crate::codec::Wire::into_wire).collect()
    };
}

macro_rules! decode {
    (same,$v:expr) => {
        $v
    };
    (scalar,$v:expr) => {
        $crate::codec::Wire::from_wire($v)?
    };
    (message,$v:expr) => {
        $crate::codec::required($v)?
    };
    (optional,$v:expr) => {
        $v.map($crate::codec::Wire::from_wire).transpose()?
    };
    (many,$v:expr) => {
        $crate::codec::collect($v)?
    };
}

macro_rules! record {
    ($ty:ident, $proto:path { $($field:ident: $kind:ident,)* }) => {
        impl $crate::codec::Wire for $ty {
            type Proto = $proto;

            fn into_wire(self) -> Self::Proto {
                Self::Proto { $($field: $crate::codec::encode!($kind, self.$field)),* }
            }

            fn from_wire(value: Self::Proto) -> std::result::Result<Self, $crate::common::Failure> {
                Ok(Self { $($field: $crate::codec::decode!($kind, value.$field)),* })
            }
        }
    };
}

macro_rules! model {
    (
        $proto:path;
        $(#[$attr:meta])* pub struct $name:ident {
            $($(#[$field_attr:meta])* pub $field:ident: $ty:ty => $kind:ident,)*
        }
    ) => {
        #[derive(Clone, Debug, Eq, PartialEq)]
        $(#[$attr])*
        pub struct $name { $($(#[$field_attr])* pub $field: $ty,)* }

        $crate::codec::record!($name, $proto { $($field: $kind,)* });
    };
}

pub(crate) use {decode, encode, model, record};

macro_rules! protocol_enum {
    ($wire:path; $(#[$attr:meta])* pub enum $name:ident { $($variant:ident),* $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        $(#[$attr])*
        pub enum $name { $($variant),* }

        impl $crate::codec::Wire for $name {
            type Proto = i32;

            fn into_wire(self) -> i32 {
                match self { $(Self::$variant => <$wire>::$variant as i32),* }
            }

            fn from_wire(value: i32) -> std::result::Result<Self, $crate::common::Failure> {
                match <$wire>::try_from(value) {
                    $(Ok(<$wire>::$variant) => Ok(Self::$variant),)*
                    _ => Err($crate::codec::missing()),
                }
            }
        }
    };
}

pub(crate) use protocol_enum;

macro_rules! identity {
    ($($ty:ty),* $(,)?) => {$(
        impl $crate::codec::Wire for $ty {
            type Proto = Self;

            fn into_wire(self) -> Self { self }

            fn from_wire(value: Self) -> std::result::Result<Self, $crate::common::Failure> {
                Ok(value)
            }
        }
    )*};
}

pub(crate) use identity;

identity!(bool);
