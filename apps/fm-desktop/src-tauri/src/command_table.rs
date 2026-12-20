//! The table of plain request/response Tauri commands (task 0488).
//!
//! Most commands only forward their arguments to one `FileManagerService` method of the same name
//! and map its error to the shared DTO. [`service_command!`] writes those, so each such command is
//! one line naming the method, its arguments and its result, instead of a hand-copied function.
//! Anything with a stream, channel, window, picker, platform call or extra logic stays an
//! explicit function in `commands.rs`; `command_parity.rs` lists what exists on one host only.
//!
//! Forms. Without `= method(…)` the command and the service method share a name and every
//! argument is passed as is; with it the call is spelled out (`= get(OperationId::from(id))`):
//! - `[async result] name(a: A) -> T;` is `service.name(a).await` returning `Result<T, ApplicationErrorDto>`
//! - `[sync result] name(a: A) -> T;` is the same without `.await`
//! - `[async plain] name(a: A) -> T;` and `[sync plain] …` return `T` directly

macro_rules! service_command {
    ($(#[$meta:meta])* [async result] $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;) => {
        $crate::command_table::service_command! {
            $(#[$meta])* [async result] $name($($arg: $ty),*) -> $ret = $name($($arg),*);
        }
    };
    ($(#[$meta:meta])* [sync result] $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;) => {
        $crate::command_table::service_command! {
            $(#[$meta])* [sync result] $name($($arg: $ty),*) -> $ret = $name($($arg),*);
        }
    };
    ($(#[$meta:meta])* [async plain] $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;) => {
        $crate::command_table::service_command! {
            $(#[$meta])* [async plain] $name($($arg: $ty),*) -> $ret = $name($($arg),*);
        }
    };
    ($(#[$meta:meta])* [sync plain] $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;) => {
        $crate::command_table::service_command! {
            $(#[$meta])* [sync plain] $name($($arg: $ty),*) -> $ret = $name($($arg),*);
        }
    };
    ($(#[$meta:meta])* [async result] $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = $method:ident($($call:expr),*);) => {
        $(#[$meta])*
        #[tauri::command]
        pub(crate) async fn $name(
            state: tauri::State<'_, crate::AppState>,
            $($arg: $ty),*
        ) -> Result<$ret, fm_transport_dto::ApplicationErrorDto> {
            state
                .service
                .$method($($call),*)
                .await
                .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
        }
    };
    ($(#[$meta:meta])* [sync result] $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = $method:ident($($call:expr),*);) => {
        $(#[$meta])*
        #[tauri::command]
        pub(crate) fn $name(
            state: tauri::State<'_, crate::AppState>,
            $($arg: $ty),*
        ) -> Result<$ret, fm_transport_dto::ApplicationErrorDto> {
            state
                .service
                .$method($($call),*)
                .map_err(|error| error.into_dto(uuid::Uuid::new_v4()))
        }
    };
    ($(#[$meta:meta])* [async plain] $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = $method:ident($($call:expr),*);) => {
        $(#[$meta])*
        #[tauri::command]
        pub(crate) async fn $name(
            state: tauri::State<'_, crate::AppState>,
            $($arg: $ty),*
        ) -> $ret {
            state.service.$method($($call),*).await
        }
    };
    ($(#[$meta:meta])* [sync plain] $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = $method:ident($($call:expr),*);) => {
        $(#[$meta])*
        #[tauri::command]
        pub(crate) fn $name(
            state: tauri::State<'_, crate::AppState>,
            $($arg: $ty),*
        ) -> $ret {
            state.service.$method($($call),*)
        }
    };
}

pub(crate) use service_command;
