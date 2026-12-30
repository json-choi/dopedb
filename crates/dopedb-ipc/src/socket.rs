//! The local socket. Only the same user of this computer can open either end.

use std::io;
use std::path::Path;

#[cfg(unix)]
pub use unix::{Listener, Stream, connect};
#[cfg(windows)]
pub use windows::{Listener, Stream, connect};

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;

    use tokio::net::{UnixListener, UnixStream};

    use super::{Path, io};

    pub type Stream = UnixStream;

    fn address(folder: &Path) -> PathBuf {
        folder.join("dopedb.sock")
    }

    pub async fn connect(folder: &Path) -> io::Result<Stream> {
        let stream = UnixStream::connect(address(folder)).await?;
        same_user(&stream)?;
        Ok(stream)
    }

    pub struct Listener(UnixListener);

    impl Listener {
        /// Fails while another app answers at this folder's socket.
        pub async fn bind(folder: &Path) -> io::Result<Self> {
            let address = address(folder);
            if UnixStream::connect(&address).await.is_ok() {
                return Err(io::ErrorKind::AddrInUse.into());
            }
            // Nobody answers, so an app that did not end properly left it behind.
            match std::fs::remove_file(&address) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let listener = UnixListener::bind(&address)?;
            std::fs::set_permissions(&address, std::fs::Permissions::from_mode(0o600))?;
            Ok(Self(listener))
        }

        pub async fn accept(&self) -> io::Result<Stream> {
            loop {
                let (stream, _) = self.0.accept().await?;
                if same_user(&stream).is_ok() {
                    return Ok(stream);
                }
            }
        }
    }

    fn same_user(stream: &UnixStream) -> io::Result<()> {
        // SAFETY: geteuid takes no arguments and cannot fail.
        #[allow(unsafe_code)]
        let own = unsafe { libc::geteuid() };
        if stream.peer_cred()?.uid() == own {
            Ok(())
        } else {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::ffi::c_void;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use std::time::Duration;
    use std::{mem, ptr};

    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
    };
    use tokio::sync::Mutex;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use super::{Path, io};

    /// The pipe gets a new random name at every start, written to a file in the user's
    /// own data folder. Nobody else can guess it and open a pipe with that name first.
    const NAME_FILE: &str = "pipe";

    pub enum Stream {
        App(NamedPipeServer),
        CommandLine(NamedPipeClient),
    }

    pub async fn connect(folder: &Path) -> io::Result<Stream> {
        let name = std::fs::read_to_string(folder.join(NAME_FILE))?;
        for _ in 0..80 {
            match ClientOptions::new().open(name.trim()) {
                Ok(client) => return Ok(Stream::CommandLine(client)),
                Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(error) => return Err(error),
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    pub struct Listener {
        name: String,
        next: Mutex<NamedPipeServer>,
    }

    impl Listener {
        /// Fails while another app answers for this folder.
        pub async fn bind(folder: &Path) -> io::Result<Self> {
            if connect(folder).await.is_ok() {
                return Err(io::ErrorKind::AddrInUse.into());
            }
            let name = format!(r"\\.\pipe\dopedb-{}", uuid::Uuid::new_v4());
            let next = Mutex::new(create(&name, true)?);
            std::fs::write(folder.join(NAME_FILE), &name)?;
            Ok(Self { name, next })
        }

        pub async fn accept(&self) -> io::Result<Stream> {
            let mut next = self.next.lock().await;
            next.connect().await?;
            let connected = mem::replace(&mut *next, create(&self.name, false)?);
            Ok(Stream::App(connected))
        }
    }

    fn create(name: &str, first: bool) -> io::Result<NamedPipeServer> {
        let descriptor = Descriptor::only_this_user()?;
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let mut options = ServerOptions::new();
        options
            .first_pipe_instance(first)
            .reject_remote_clients(true);
        // SAFETY: the attributes and the descriptor they point to live until the call
        // returns, which is as long as Windows reads them.
        unsafe {
            options.create_with_security_attributes_raw(
                name,
                ptr::from_mut(&mut attributes).cast::<c_void>(),
            )
        }
    }

    struct Descriptor(PSECURITY_DESCRIPTOR);

    impl Descriptor {
        /// Full access for this user and the system, and for nobody else.
        fn only_this_user() -> io::Result<Self> {
            let user = current_user()?;
            let rules: Vec<u16> = format!("O:{user}D:P(A;;GA;;;SY)(A;;GA;;;{user})\0")
                .encode_utf16()
                .collect();
            let mut descriptor = ptr::null_mut();
            // SAFETY: `rules` ends with a zero and `descriptor` receives a pointer that
            // `Drop` frees.
            check(unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    rules.as_ptr(),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    ptr::null_mut(),
                )
            })?;
            Ok(Self(descriptor))
        }
    }

    impl Drop for Descriptor {
        fn drop(&mut self) {
            // SAFETY: allocated by the conversion above, and freed only here.
            unsafe { LocalFree(self.0) };
        }
    }

    /// The user's security identifier as text.
    fn current_user() -> io::Result<String> {
        let mut token: HANDLE = ptr::null_mut();
        // SAFETY: the pseudo handle of this process is always valid.
        check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
        // Aligned for TOKEN_USER, and larger than any security identifier.
        let mut buffer = [0_u64; 32];
        let mut length = 0;
        // SAFETY: the buffer is as large as stated; the token is closed right after.
        let read = check(unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                mem::size_of_val(&buffer) as u32,
                &mut length,
            )
        });
        // SAFETY: opened above and not used again.
        unsafe { CloseHandle(token) };
        read?;
        let mut text = ptr::null_mut();
        // SAFETY: Windows filled the buffer with a TOKEN_USER whose identifier is stored
        // in the same buffer. The text it returns ends with a zero and is freed here.
        unsafe {
            let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
            check(ConvertSidToStringSidW(user.User.Sid, &mut text))?;
            let length = (0..).take_while(|at| *text.add(*at) != 0).count();
            let user = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            LocalFree(text.cast());
            Ok(user)
        }
    }

    fn check(succeeded: i32) -> io::Result<()> {
        if succeeded == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    impl AsyncRead for Stream {
        fn poll_read(
            self: Pin<&mut Self>,
            context: &mut Context<'_>,
            buffer: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let result = match self.get_mut() {
                Self::App(pipe) => Pin::new(pipe).poll_read(context, buffer),
                Self::CommandLine(pipe) => Pin::new(pipe).poll_read(context, buffer),
            };
            match result {
                // Windows reports a closed pipe as an error, not as the end.
                Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::BrokenPipe => {
                    Poll::Ready(Ok(()))
                }
                result => result,
            }
        }
    }

    impl AsyncWrite for Stream {
        fn poll_write(
            self: Pin<&mut Self>,
            context: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            match self.get_mut() {
                Self::App(pipe) => Pin::new(pipe).poll_write(context, bytes),
                Self::CommandLine(pipe) => Pin::new(pipe).poll_write(context, bytes),
            }
        }

        fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
            match self.get_mut() {
                Self::App(pipe) => Pin::new(pipe).poll_flush(context),
                Self::CommandLine(pipe) => Pin::new(pipe).poll_flush(context),
            }
        }

        fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
            match self.get_mut() {
                Self::App(pipe) => Pin::new(pipe).poll_shutdown(context),
                Self::CommandLine(pipe) => Pin::new(pipe).poll_shutdown(context),
            }
        }
    }
}
