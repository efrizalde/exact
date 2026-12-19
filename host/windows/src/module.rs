//! Native logic module (`rust.module`) for the Windows preview host.
//!
//! Fork slice (koko-windows-host): load the app's logic cdylib
//! (e.g. `koko-logic.dll`) through the versioned `exact-logic-abi`
//! seam, run the metadata/bind/activate handshake, and answer the
//! engine's app-source calls from it. Answers that stage host work
//! (`Answer::Later`: HTTP, sockets, storage) are refused by name
//! until the HTTP/source carrier slice lands; nothing is faked.
use display::{Answer, Calls};
use exact_data_seam::{Answer as SeamAnswer, Store, Value};
use std::path::{Path, PathBuf};

/// One loaded module session speaking bounded byte requests.
pub trait RawModule {
    fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String>;
}

/// A module session after the metadata/bind/activate handshake.
pub struct ModuleSession<M: RawModule> {
    raw: M,
    store: Store,
    pub app_id: String,
}

impl<M: RawModule> ModuleSession<M> {
    pub fn open(mut raw: M, plan: &[u8]) -> Result<Self, String> {
        let (app_id, grants) =
            exact_logic_abi::metadata_reply(&raw.dispatch(&exact_logic_abi::metadata_request())?)?;
        let bind = exact_logic_abi::bind_request(plan)?;
        exact_logic_abi::unit_reply(&raw.dispatch(&bind)?)?;
        exact_logic_abi::unit_reply(&raw.dispatch(&exact_logic_abi::activate_request())?)?;
        Ok(Self {
            raw,
            store: Store::new(&grants, []),
            app_id,
        })
    }

    /// Answer one app-source call. A staged host request is an
    /// honest refusal naming the source, not a fabricated value.
    pub fn call(&mut self, source: &str, args: &[Value]) -> Result<Value, String> {
        let request = exact_logic_abi::call_request(None, &self.store, source, args, None)?;
        let reply = self.raw.dispatch(&request)?;
        match exact_logic_abi::call_reply(&reply, &mut self.store) {
            Ok(SeamAnswer::Now(value)) => Ok(value),
            Ok(SeamAnswer::Later(_)) => Err(format!(
                "native module staged host work for `{source}`; \
                 the Windows preview has no HTTP/source carrier yet"
            )),
            Err(error) => Err(format!("{source}: {error}")),
        }
    }
}

/// The engine's app functions, answered by the loaded module when
/// one is configured and refused by name when none is.
pub struct ModuleCalls {
    session: Option<ModuleSession<DllModule>>,
}

impl ModuleCalls {
    pub fn none() -> Self {
        Self { session: None }
    }

    /// Load `path` and bind it to `plan`. A configured module that
    /// fails to load is an error, never a silent degradation.
    pub fn load(path: &Path, plan: &[u8]) -> Result<Self, String> {
        let raw = DllModule::load(path)?;
        let session = ModuleSession::open(raw, plan)
            .map_err(|e| format!("native module {}: {e}", path.display()))?;
        eprintln!(
            "exact-windows: native module {} loaded ({})",
            path.display(),
            session.app_id
        );
        Ok(Self {
            session: Some(session),
        })
    }

    /// `EXACT_WINDOWS_MODULE=<dll>` selects the module, mirroring
    /// `EXACT_WINDOWS_DEGRADE`. Unset means no module.
    pub fn from_env(plan: &[u8]) -> Result<Self, String> {
        match std::env::var_os("EXACT_WINDOWS_MODULE") {
            Some(path) if !path.is_empty() => Self::load(&PathBuf::from(path), plan),
            _ => Ok(Self::none()),
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.session.is_some()
    }

    pub fn app_id(&self) -> Option<&str> {
        self.session.as_ref().map(|session| session.app_id.as_str())
    }
}

impl Calls for ModuleCalls {
    fn call(&mut self, source: &str, arguments: &[Value], answer: Answer) {
        let result = match &mut self.session {
            Some(session) => session.call(source, arguments),
            None => Err(format!(
                "no function answers `{source}`; give the host the app's calls \
                 (set EXACT_WINDOWS_MODULE to the logic dll)"
            )),
        };
        answer.give(result);
    }
}

/// The cdylib end of the seam: `exact_logic_*` exports resolved at
/// load, ABI checked before any session is created.
pub struct DllModule {
    #[cfg(windows)]
    inner: windows::Loaded,
    #[cfg(not(windows))]
    _private: (),
}

impl DllModule {
    pub fn load(path: &Path) -> Result<Self, String> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: windows::Loaded::load(path)?,
            })
        }
        #[cfg(not(windows))]
        {
            Err(format!(
                "native modules load on Windows only; cannot load {} here",
                path.display()
            ))
        }
    }
}

impl RawModule for DllModule {
    fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String> {
        #[cfg(windows)]
        {
            self.inner.dispatch(input)
        }
        #[cfg(not(windows))]
        {
            let _ = input;
            Err("native module is not loaded".into())
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    type AbiFn = unsafe extern "C" fn() -> u32;
    type CreateFn = unsafe extern "C" fn() -> usize;
    type DestroyFn = unsafe extern "C" fn(usize);
    type AllocFn = unsafe extern "C" fn(u32) -> usize;
    type DeallocFn = unsafe extern "C" fn(usize, u32);
    type CallFn = unsafe extern "C" fn(usize, usize, u32) -> u32;
    type OutputFn = unsafe extern "C" fn(usize) -> usize;
    type OutputLenFn = unsafe extern "C" fn(usize) -> u32;

    pub struct Loaded {
        module: HMODULE,
        session: usize,
        destroy: DestroyFn,
        alloc: AllocFn,
        dealloc: DeallocFn,
        call: CallFn,
        output: OutputFn,
        output_len: OutputLenFn,
    }

    // The session is only touched through &mut self on the engine
    // thread; the handle itself is process-wide.
    unsafe impl Send for Loaded {}

    impl Loaded {
        pub fn load(path: &Path) -> Result<Self, String> {
            let wide: Vec<u16> = OsStr::new(path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: wide is NUL-terminated; the returned handle is
            // owned here and freed in Drop after the session ends.
            let module = unsafe { LoadLibraryW(wide.as_ptr()) };
            if module.is_null() {
                return Err(format!(
                    "cannot load native module {}: {}",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            let loaded = Self::resolve(module).inspect_err(|_| {
                // SAFETY: module came from LoadLibraryW above and no
                // session was created from it yet.
                unsafe { FreeLibrary(module) };
            })?;
            Ok(loaded)
        }

        fn resolve(module: HMODULE) -> Result<Self, String> {
            // SAFETY: each name is a NUL-terminated export the logic
            // ABI macro emits with exactly these signatures; a null
            // result is refused before any transmute is called.
            unsafe {
                let symbol = |name: &[u8]| -> Result<usize, String> {
                    match GetProcAddress(module, name.as_ptr()) {
                        Some(proc) => Ok(proc as usize),
                        None => Err(format!(
                            "native module lacks export {}",
                            String::from_utf8_lossy(&name[..name.len() - 1])
                        )),
                    }
                };
                let abi: AbiFn = std::mem::transmute(symbol(b"exact_logic_abi\0")?);
                if abi() != exact_logic_abi::ABI {
                    return Err(format!(
                        "native module ABI {} differs from host ABI {}",
                        abi(),
                        exact_logic_abi::ABI
                    ));
                }
                let create: CreateFn = std::mem::transmute(symbol(b"exact_logic_create\0")?);
                let session = create();
                if session == 0 {
                    return Err("native module session creation failed".into());
                }
                Ok(Self {
                    module,
                    session,
                    destroy: std::mem::transmute(symbol(b"exact_logic_destroy\0")?),
                    alloc: std::mem::transmute(symbol(b"exact_logic_alloc\0")?),
                    dealloc: std::mem::transmute(symbol(b"exact_logic_dealloc\0")?),
                    call: std::mem::transmute(symbol(b"exact_logic_call\0")?),
                    output: std::mem::transmute(symbol(b"exact_logic_output\0")?),
                    output_len: std::mem::transmute(symbol(b"exact_logic_output_len\0")?),
                })
            }
        }

        pub fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String> {
            let len = u32::try_from(input.len())
                .map_err(|_| "native module request too large".to_string())?;
            // SAFETY: alloc/dealloc are the module's own pair; the
            // input buffer is freed with its exact length on every
            // path, and the output is copied before the next call.
            unsafe {
                let ptr = (self.alloc)(len);
                if ptr == 0 {
                    return Err("native module refused the request buffer".into());
                }
                std::ptr::copy_nonoverlapping(input.as_ptr(), ptr as *mut u8, input.len());
                let failed = (self.call)(self.session, ptr, len);
                (self.dealloc)(ptr, len);
                if failed != 0 {
                    return Err("native module dispatch failed".into());
                }
                let out_len = (self.output_len)(self.session) as usize;
                if out_len > exact_logic_abi::MAX_MESSAGE {
                    return Err("native module reply too large".into());
                }
                let out = (self.output)(self.session) as *const u8;
                if out.is_null() && out_len != 0 {
                    return Err("native module reply is missing".into());
                }
                Ok(std::slice::from_raw_parts(out, out_len).to_vec())
            }
        }
    }

    impl Drop for Loaded {
        fn drop(&mut self) {
            // SAFETY: session and module are owned here; the session
            // ends before its code is unloaded.
            unsafe {
                (self.destroy)(self.session);
                FreeLibrary(self.module);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_data_seam::{DataError, DataSource};

    /// In-process stand-in for the cdylib: the same Session the
    /// export macro wraps, so the handshake and call path tested
    /// here are the ones the DLL runs.
    struct Fixture(exact_logic_abi::Session<FixtureData>);
    struct FixtureData;

    impl DataSource for FixtureData {
        fn app_id(&self) -> &str {
            "test.fixture"
        }
        fn grants(&self) -> &str {
            ""
        }
        fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            _store: &mut Store,
            source: &str,
            args: &[Value],
        ) -> Result<SeamAnswer, DataError> {
            match source {
                "greeting" => Ok(SeamAnswer::Now(Value::from("hello"))),
                "echo" => Ok(SeamAnswer::Now(
                    args.first().cloned().unwrap_or(Value::Unit),
                )),
                _ => Err(DataError::UnknownSource(source.into())),
            }
        }
    }

    impl RawModule for Fixture {
        fn dispatch(&mut self, input: &[u8]) -> Result<Vec<u8>, String> {
            self.0.dispatch(input)?;
            Ok(self.0.output().to_vec())
        }
    }

    fn plan_bytes() -> Vec<u8> {
        // Bind decodes the plan, so the fixture binds a real one.
        contract::compile(include_str!("../tests/tally.contract"))
            .unwrap()
            .encode()
    }

    #[test]
    fn handshake_and_call_answer_from_the_module() {
        let raw = Fixture(exact_logic_abi::Session::new(FixtureData));
        let mut session = ModuleSession::open(raw, &plan_bytes()).unwrap();
        assert_eq!(session.app_id, "test.fixture");
        assert_eq!(session.call("greeting", &[]).unwrap(), Value::from("hello"));
        assert_eq!(
            session.call("echo", &[Value::Number(41.0)]).unwrap(),
            Value::Number(41.0)
        );
        let unknown = session.call("nope", &[]).unwrap_err();
        assert!(unknown.contains("nope"), "{unknown}");
    }
}
