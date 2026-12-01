//! System audio capture (FR-01) with a Core Audio process tap (macOS 14.4+).
//!
//! A *global tap* receives the mix of everything the Mac is playing (Teams,
//! Meet, Zoom...). It never touches the microphone and, unlike
//! screen capture APIs, it only needs the **"System Audio Recording Only"**
//! permission (`NSAudioCaptureUsageDescription`), not screen recording.
//!
//! Pipeline: process tap → private aggregate device → IO block → mono mixdown
//! → resample to 16 kHz → channel.
//!
//! Two things change under our feet during a call, typically when Teams turns
//! on the microphone of Bluetooth headphones (they switch to their low quality
//! "headset" mode):
//! - the device sample rate drops (48 kHz → 24 or 16 kHz), so the rate is
//!   watched and the resampler follows it, otherwise Whisper gets sped-up
//!   audio and makes up text;
//! - the headphones' microphone shows up as an extra input stream of the
//!   aggregate device, before the tap, so only the tap stream (the last one)
//!   is read, never the microphone.

use crossbeam_channel::Sender;

pub const SAMPLE_RATE: usize = 16_000;

/// State of the "System Audio Recording Only" permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    Granted,
    Denied,
    /// The user was never asked: the prompt appears on first capture.
    Unknown,
}

pub fn permission() -> Permission {
    #[cfg(target_os = "macos")]
    {
        tcc::preflight()
    }
    #[cfg(not(target_os = "macos"))]
    Permission::Granted
}

/// Shows the system prompt when the user was never asked and waits for the
/// answer. Returns the resulting state.
pub fn request_permission() -> Permission {
    #[cfg(target_os = "macos")]
    {
        tcc::request()
    }
    #[cfg(not(target_os = "macos"))]
    Permission::Granted
}

/// Access to the audio-capture TCC service.
///
/// Apple offers no public API to query this permission, so we use the TCC
/// SPI (`TCCAccessPreflight` / `TCCAccessRequest`), the same approach as
/// Apple's sample code community (e.g. AudioCap). If the symbols are missing
/// we report `Unknown` and macOS prompts by itself when the tap starts.
#[cfg(target_os = "macos")]
mod tcc {
    use super::Permission;
    use block2::RcBlock;
    use objc2_core_foundation::{CFDictionary, CFString};
    use std::ffi::{CStr, c_int, c_void};
    use std::time::Duration;

    const SERVICE: &str = "kTCCServiceAudioCapture";

    type PreflightFn = unsafe extern "C" fn(*const CFString, *const CFDictionary) -> c_int;
    type RequestFn = unsafe extern "C" fn(
        *const CFString,
        *const CFDictionary,
        *mut block2::DynBlock<dyn Fn(u8)>,
    );

    unsafe extern "C" {
        fn dlopen(path: *const i8, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const i8) -> *mut c_void;
    }

    fn symbol(name: &CStr) -> Option<*mut c_void> {
        const RTLD_LAZY: c_int = 1;
        let path = c"/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC";
        unsafe {
            let handle = dlopen(path.as_ptr(), RTLD_LAZY);
            if handle.is_null() {
                return None;
            }
            let sym = dlsym(handle, name.as_ptr());
            (!sym.is_null()).then_some(sym)
        }
    }

    pub fn preflight() -> Permission {
        let Some(sym) = symbol(c"TCCAccessPreflight") else {
            return Permission::Unknown;
        };
        let f: PreflightFn = unsafe { std::mem::transmute(sym) };
        let service = CFString::from_str(SERVICE);
        match unsafe { f(&*service, std::ptr::null()) } {
            0 => Permission::Granted,
            1 => Permission::Denied,
            _ => Permission::Unknown,
        }
    }

    pub fn request() -> Permission {
        let current = preflight();
        if current != Permission::Unknown {
            return current;
        }
        let Some(sym) = symbol(c"TCCAccessRequest") else {
            return Permission::Unknown;
        };
        let f: RequestFn = unsafe { std::mem::transmute(sym) };
        let (tx, rx) = crossbeam_channel::bounded::<bool>(1);
        let block = RcBlock::new(move |granted: u8| {
            let _ = tx.try_send(granted != 0);
        });
        let service = CFString::from_str(SERVICE);
        unsafe { f(&*service, std::ptr::null(), RcBlock::as_ptr(&block)) };
        // The user may take a while to answer the dialog.
        match rx.recv_timeout(Duration::from_secs(120)) {
            Ok(true) => Permission::Granted,
            Ok(false) => Permission::Denied,
            Err(_) => preflight(),
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use anyhow::{Result, anyhow, bail};
    use block2::RcBlock;
    use objc2::AllocAnyThread;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_core_audio::*;
    use objc2_core_audio_types::{AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp};
    use objc2_core_foundation::CFDictionary;
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};
    use std::ffi::{CStr, c_void};
    use std::ptr::NonNull;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

    fn check(status: i32, what: &str) -> Result<()> {
        if status == 0 {
            Ok(())
        } else {
            Err(anyhow!("{what} failed (OSStatus {status})"))
        }
    }

    fn address(selector: u32) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        }
    }

    /// Reads a plain-old-data property (integers, ids, `AudioStreamBasicDescription`).
    unsafe fn get<T: Copy>(object: AudioObjectID, selector: u32, what: &str) -> Result<T> {
        let addr = address(selector);
        // SAFETY: only used with POD types, for which all-zero is valid.
        let mut value: T = unsafe { std::mem::zeroed() };
        let mut size = std::mem::size_of::<T>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                NonNull::from(&addr),
                0,
                std::ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut value).cast(),
            )
        };
        check(status, what)?;
        Ok(value)
    }

    unsafe fn get_string(
        object: AudioObjectID,
        selector: u32,
        what: &str,
    ) -> Result<Retained<NSString>> {
        let ptr: usize = unsafe { get(object, selector, what)? };
        if ptr == 0 {
            bail!("{what}: empty value");
        }
        // CFStringRef is toll-free bridged to NSString and returned +1.
        unsafe { Retained::from_raw(ptr as *mut NSString) }.ok_or_else(|| anyhow!("{what}: null"))
    }

    fn key(k: &CStr) -> Retained<NSString> {
        NSString::from_str(k.to_str().unwrap_or_default())
    }

    fn dict(entries: &[(&CStr, &AnyObject)]) -> Retained<NSDictionary<NSString, AnyObject>> {
        let keys: Vec<Retained<NSString>> = entries.iter().map(|(k, _)| key(k)).collect();
        let key_refs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
        let values: Vec<&AnyObject> = entries.iter().map(|(_, v)| *v).collect();
        NSDictionary::from_slices(&key_refs, &values)
    }

    /// Averages each output sample over the input samples it covers (box
    /// filter + decimation). Plenty for speech going into Whisper.
    struct Resampler {
        input_rate: f64,
        step: f64,
        pos: f64,
        acc: f32,
        n: u32,
        out: Vec<f32>,
    }

    impl Resampler {
        fn new(input_rate: f64) -> Self {
            Self {
                input_rate,
                step: SAMPLE_RATE as f64 / input_rate,
                pos: 0.0,
                acc: 0.0,
                n: 0,
                out: Vec::new(),
            }
        }

        fn set_rate(&mut self, input_rate: f64) {
            self.input_rate = input_rate;
            self.step = SAMPLE_RATE as f64 / input_rate;
        }

        fn push(&mut self, sample: f32) {
            self.acc += sample;
            self.n += 1;
            self.pos += self.step;
            if self.pos >= 1.0 {
                self.pos -= 1.0;
                self.out.push(self.acc / self.n as f32);
                self.acc = 0.0;
                self.n = 0;
            }
        }
    }

    type IoBlock = dyn Fn(
        NonNull<AudioTimeStamp>,
        NonNull<AudioBufferList>,
        NonNull<AudioTimeStamp>,
        NonNull<AudioBufferList>,
        NonNull<AudioTimeStamp>,
    );

    pub struct Capture {
        tap: AudioObjectID,
        device: AudioObjectID,
        proc_id: AudioDeviceIOProcID,
        _block: RcBlock<IoBlock>,
        watching: Arc<AtomicBool>,
        watcher: Option<std::thread::JoinHandle<()>>,
    }

    // The ids are plain integers; the block is only invoked by Core Audio.
    unsafe impl Send for Capture {}

    impl Capture {
        pub fn start(tx: Sender<Vec<f32>>) -> Result<Self> {
            unsafe { Self::start_inner(tx) }
        }

        unsafe fn start_inner(tx: Sender<Vec<f32>>) -> Result<Self> {
            // 1. Mono global tap of every process except ourselves.
            let own = own_process_object().unwrap_or(0);
            let excluded = if own != 0 {
                NSArray::from_retained_slice(&[NSNumber::new_u32(own)])
            } else {
                NSArray::new()
            };
            let description = unsafe {
                CATapDescription::initMonoGlobalTapButExcludeProcesses(
                    CATapDescription::alloc(),
                    &excluded,
                )
            };
            unsafe {
                description.setName(&NSString::from_str("Esperanto"));
                description.setPrivate(true);
                description.setMuteBehavior(CATapMuteBehavior(0)); // CATapUnmuted
            }
            let mut tap: AudioObjectID = 0;
            check(
                unsafe { AudioHardwareCreateProcessTap(Some(&description), &mut tap) },
                "creating the system audio tap",
            )?;

            match unsafe { Self::attach(tap, &description, tx) } {
                Ok(c) => Ok(c),
                Err(e) => {
                    unsafe { AudioHardwareDestroyProcessTap(tap) };
                    Err(e)
                }
            }
        }

        unsafe fn attach(
            tap: AudioObjectID,
            description: &CATapDescription,
            tx: Sender<Vec<f32>>,
        ) -> Result<Self> {
            let tap_uid = unsafe { description.UUID() }.UUIDString();

            // 2. Private aggregate device around the default output + the tap.
            let output: AudioObjectID = unsafe {
                get(
                    kAudioObjectSystemObject as AudioObjectID,
                    kAudioHardwarePropertyDefaultSystemOutputDevice,
                    "reading the default output device",
                )?
            };
            let output_uid = unsafe {
                get_string(
                    output,
                    kAudioDevicePropertyDeviceUID,
                    "reading the output UID",
                )?
            };
            // Tests can build the aggregate around another device (e.g. one
            // with a microphone) without changing the system output.
            #[cfg(test)]
            let output_uid = match std::env::var("ESPERANTO_CAPTURE_DEVICE_UID") {
                Ok(uid) => NSString::from_str(&uid),
                Err(_) => output_uid,
            };

            let uid = NSUUID::new().UUIDString();
            let yes = NSNumber::new_bool(true);
            let no = NSNumber::new_bool(false);
            let sub_device = dict(&[(kAudioSubDeviceUIDKey, &output_uid)]);
            let sub_tap = dict(&[
                (kAudioSubTapUIDKey, &tap_uid),
                (kAudioSubTapDriftCompensationKey, &yes),
            ]);
            let sub_devices = NSArray::from_retained_slice(&[sub_device]);
            let taps = NSArray::from_retained_slice(&[sub_tap]);
            let name = NSString::from_str("Esperanto system audio");
            let aggregate = dict(&[
                (kAudioAggregateDeviceNameKey, &name),
                (kAudioAggregateDeviceUIDKey, &uid),
                (kAudioAggregateDeviceMainSubDeviceKey, &output_uid),
                (kAudioAggregateDeviceIsPrivateKey, &yes),
                (kAudioAggregateDeviceIsStackedKey, &no),
                (kAudioAggregateDeviceTapAutoStartKey, &yes),
                (kAudioAggregateDeviceSubDeviceListKey, &sub_devices),
                (kAudioAggregateDeviceTapListKey, &taps),
            ]);
            let cf: &CFDictionary =
                unsafe { &*(Retained::as_ptr(&aggregate) as *const CFDictionary) };
            let mut device: AudioObjectID = 0;
            check(
                unsafe { AudioHardwareCreateAggregateDevice(cf, NonNull::from(&mut device)) },
                "creating the capture device",
            )?;

            match unsafe { Self::run(tap, device, tx) } {
                Ok(c) => Ok(c),
                Err(e) => {
                    unsafe { AudioHardwareDestroyAggregateDevice(device) };
                    Err(e)
                }
            }
        }

        unsafe fn run(
            tap: AudioObjectID,
            device: AudioObjectID,
            tx: Sender<Vec<f32>>,
        ) -> Result<Self> {
            // 3. The tap format (float32, usually 48 kHz). The data reaches
            //    the IO block at the aggregate device's rate, which follows
            //    the output device and can change mid-session.
            let format: AudioStreamBasicDescription =
                unsafe { get(tap, kAudioTapPropertyFormat, "reading the tap format")? };
            let device_rate = move || unsafe {
                get::<f64>(device, kAudioDevicePropertyNominalSampleRate, "reading the sample rate")
                    .ok()
                    .filter(|r| *r >= 8000.0)
            };
            let initial = device_rate().unwrap_or(format.mSampleRate);
            log::info!(
                "system audio tap: {} Hz, {} channel(s); capture device at {initial} Hz",
                format.mSampleRate,
                format.mChannelsPerFrame
            );
            let rate = Arc::new(AtomicU64::new(initial.to_bits()));
            let streams_seen = Arc::new(AtomicUsize::new(0));

            let resampler = parking_lot::Mutex::new(Resampler::new(initial));
            let block_rate = rate.clone();
            let block_streams = streams_seen.clone();
            let block = RcBlock::new(
                move |_now: NonNull<AudioTimeStamp>,
                      input: NonNull<AudioBufferList>,
                      _in_time: NonNull<AudioTimeStamp>,
                      _out: NonNull<AudioBufferList>,
                      _out_time: NonNull<AudioTimeStamp>| {
                    let list = unsafe { input.as_ref() };
                    let n_buffers = list.mNumberBuffers as usize;
                    if n_buffers == 0 {
                        return;
                    }
                    block_streams.store(n_buffers, Ordering::Relaxed);
                    let buffers =
                        unsafe { std::slice::from_raw_parts(list.mBuffers.as_ptr(), n_buffers) };
                    // Sub-device inputs (a headset microphone) come first; the
                    // tap, which is mono, is always the last stream.
                    let b = &buffers[n_buffers - 1];
                    if b.mData.is_null() {
                        return;
                    }
                    let mut r = resampler.lock();
                    let current = f64::from_bits(block_rate.load(Ordering::Relaxed));
                    if current != r.input_rate {
                        r.set_rate(current);
                    }
                    let ch = (b.mNumberChannels as usize).max(1);
                    let data = unsafe {
                        std::slice::from_raw_parts(b.mData as *const f32, b.mDataByteSize as usize / 4)
                    };
                    for frame in data.chunks_exact(ch) {
                        r.push(frame.iter().sum::<f32>() / ch as f32);
                    }
                    if !r.out.is_empty() {
                        let _ = tx.try_send(std::mem::take(&mut r.out));
                    }
                },
            );

            // Follows rate changes (and logs the stream layout) off the
            // real-time thread.
            let watching = Arc::new(AtomicBool::new(true));
            let watcher = {
                let watching = watching.clone();
                let rate = rate.clone();
                std::thread::Builder::new()
                    .name("audio-watch".into())
                    .spawn(move || {
                        let mut streams = 0;
                        while watching.load(Ordering::Relaxed) {
                            std::thread::sleep(std::time::Duration::from_millis(200));
                            if let Some(now) = device_rate() {
                                let before = f64::from_bits(rate.swap(now.to_bits(), Ordering::Relaxed));
                                if before != now {
                                    log::info!("capture device sample rate changed: {before} Hz -> {now} Hz");
                                }
                            }
                            let seen = streams_seen.load(Ordering::Relaxed);
                            if seen != streams {
                                streams = seen;
                                log::info!("capture device input streams: {seen} (reading the last, the tap)");
                            }
                        }
                    })
                    .ok()
            };

            // 4. Start pulling audio.
            let mut proc_id: AudioDeviceIOProcID = None;
            check(
                unsafe {
                    AudioDeviceCreateIOProcIDWithBlock(
                        NonNull::from(&mut proc_id),
                        device,
                        None,
                        RcBlock::as_ptr(&block),
                    )
                },
                "registering the audio callback",
            )?;
            if let Err(e) = check(
                unsafe { AudioDeviceStart(device, proc_id) },
                "starting the capture",
            ) {
                unsafe { AudioDeviceDestroyIOProcID(device, proc_id) };
                return Err(e);
            }
            Ok(Self {
                tap,
                device,
                proc_id,
                _block: block,
                watching,
                watcher,
            })
        }

        pub fn stop(mut self) {
            self.watching.store(false, Ordering::Relaxed);
            if let Some(w) = self.watcher.take() {
                let _ = w.join();
            }
            unsafe {
                AudioDeviceStop(self.device, self.proc_id);
                AudioDeviceDestroyIOProcID(self.device, self.proc_id);
                AudioHardwareDestroyAggregateDevice(self.device);
                AudioHardwareDestroyProcessTap(self.tap);
            }
        }
    }

    /// Core Audio object of this process, so our own sounds are not captured.
    fn own_process_object() -> Option<AudioObjectID> {
        let pid = std::process::id() as i32;
        let addr = address(kAudioHardwarePropertyTranslatePIDToProcessObject);
        let mut object: AudioObjectID = 0;
        let mut size = std::mem::size_of::<AudioObjectID>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                kAudioObjectSystemObject as AudioObjectID,
                NonNull::from(&addr),
                std::mem::size_of::<i32>() as u32,
                &pid as *const i32 as *const c_void,
                NonNull::from(&mut size),
                NonNull::from(&mut object).cast(),
            )
        };
        (status == 0 && object != 0).then_some(object)
    }
}

#[cfg(target_os = "macos")]
pub use imp::Capture;

#[cfg(not(target_os = "macos"))]
pub struct Capture;

#[cfg(not(target_os = "macos"))]
impl Capture {
    pub fn start(_tx: Sender<Vec<f32>>) -> anyhow::Result<Self> {
        anyhow::bail!("system audio capture is only implemented for macOS")
    }
    pub fn stop(self) {}
}
