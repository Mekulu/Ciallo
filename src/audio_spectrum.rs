// WASAPI loopback, kept on the music feedback thread. Samples stay in memory.
// Five band-pass RMS envelopes give independent, audio-driven bar heights.
use std::{ptr, time::{Duration, Instant}};

#[repr(C)]
struct UnknownVtbl {
    _query: usize,
    _add: usize,
    release: extern "system" fn(*mut Obj) -> u32,
}

#[repr(C)]
struct ClientVtbl {
    _unknown: UnknownVtbl,
    initialize: extern "system" fn(*mut Obj, i32, u32, i64, i64, *const c_void, *const Guid) -> i32,
    _size: usize, _latency: usize, _padding: usize, _supported: usize,
    mix: extern "system" fn(*mut Obj, *mut *mut u8) -> i32,
    _period: usize, start: extern "system" fn(*mut Obj) -> i32,
    stop: extern "system" fn(*mut Obj) -> i32, _reset: usize, _event: usize,
    service: extern "system" fn(*mut Obj, *const Guid, *mut *mut Obj) -> i32,
}
#[repr(C)]
struct CaptureVtbl {
    _unknown: UnknownVtbl,
    buffer: extern "system" fn(*mut Obj, *mut *mut u8, *mut u32, *mut u32, *mut u64, *mut u64) -> i32,
    done: extern "system" fn(*mut Obj, u32) -> i32,
    next: extern "system" fn(*mut Obj, *mut u32) -> i32,
}
const IID_AUDIO_CLIENT: Guid = Guid(0x1CB9_AD4C,0xDBFA,0x4C32,[0xB1,0x78,0xC2,0xF5,0x68,0xA7,0x03,0xB2]);
const IID_AUDIO_CAPTURE: Guid = Guid(0xC8AD_BD64,0xE71E,0x48A0,[0xA4,0xDE,0x18,0x5C,0x39,0x5C,0xD3,0x17]);
const DEVICE_RECHECK: Duration = Duration::from_secs(2);
const BUFFER_SILENT: u32 = 2;

#[link(name="ole32")]
extern "system" { fn CoTaskMemFree(value:*mut c_void); }

struct ComPtr(*mut Obj);

impl ComPtr {
    // SAFETY: a non-null out value must own one COM reference.
    unsafe fn receive(call: impl FnOnce(*mut *mut Obj) -> i32) -> Option<Self> {
        let mut ptr = Self(ptr::null_mut());
        (call(&mut ptr.0) >= 0 && !ptr.0.is_null()).then_some(ptr)
    }

    // SAFETY: T must be the vtable of this interface or its IUnknown prefix.
    unsafe fn vtable<T>(&self) -> &T {
        unsafe { &*(*self.0).vtbl.cast::<T>() }
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: IUnknown is the prefix of every interface received here.
            unsafe { (self.vtable::<UnknownVtbl>().release)(self.0) };
        }
    }
}

struct TaskMem<T>(*mut T);

impl<T> TaskMem<T> {
    // SAFETY: a non-null out value must be owned task-allocator memory.
    unsafe fn receive(call: impl FnOnce(*mut *mut T) -> i32) -> Option<Self> {
        let mut ptr = Self(ptr::null_mut());
        (call(&mut ptr.0) >= 0 && !ptr.0.is_null()).then_some(ptr)
    }
}

impl<T> Drop for TaskMem<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the task allocator owns the memory returned by the API.
            unsafe { CoTaskMemFree(self.0.cast()) };
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Band { b0:f32, b2:f32, a1:f32, a2:f32, z1:f32, z2:f32 }
impl Band {
    fn new(rate:f32, hz:f32)->Self {
        let w=2.0*std::f32::consts::PI*hz/rate;
        let alpha=w.sin()/(2.0*0.8);let a0=1.0+alpha;
        Self{b0:alpha/a0,b2:-alpha/a0,a1:-2.0*w.cos()/a0,a2:(1.0-alpha)/a0,..Self::default()}
    }
    fn feed(&mut self,x:f32)->f32 {
        let y=self.b0*x+self.z1;
        self.z1=-self.a1*y+self.z2;self.z2=self.b2*x-self.a2*y;y
    }
}
struct Energy { filters:[Band;5], sums:[f64;5], frames:usize, peaks:[f32;5], levels:[f32;5] }
impl Energy {
    fn new(rate:f32)->Self { Self{filters:[80.0f32,250.0,750.0,2200.0,6500.0].map(|hz|Band::new(rate,hz.min(rate*0.4))),sums:[0.0;5],frames:0,peaks:[0.0;5],levels:[0.0;5]} }
    fn feed(&mut self,x:f32) {
        let x=if x.is_finite(){x.clamp(-1.0,1.0)}else{0.0};
        for(i,filter)in self.filters.iter_mut().enumerate(){let y=filter.feed(x)as f64;self.sums[i]+=y*y}
        self.frames+=1;
    }
    fn finish(&mut self)->[f32;5] {
        let rms=self.sums.map(|sum|(sum/self.frames.max(1)as f64).sqrt()as f32);
        let strongest=rms.iter().copied().fold(0.0,f32::max);
        for i in 0..5 {
            // The UI owns the attack/release envelope. Keep small real changes
            // here rather than holding the bars until a large volume jump.
            self.peaks[i]=(self.peaks[i]*0.997).max(rms[i]).max(strongest*0.20).max(0.0003);
            let target=((rms[i]/self.peaks[i]-0.08)/0.92).clamp(0.0,1.0).powf(1.6);
            if (target-self.levels[i]).abs()>0.008 || target==0.0 {
                self.levels[i]=target;
            }
        }
        self.sums=[0.0;5];self.frames=0;self.levels
    }
}
struct Running<S> {
    device: String,
    stream: S,
    energy: Energy,
}

struct Connection<S> {
    running: Option<Running<S>>,
    checked: Option<Instant>,
}

impl<S> Connection<S> {
    fn new() -> Self {
        Self { running: None, checked: None }
    }

    fn release_stream(&mut self) {
        self.running = None;
        self.checked = None;
    }

    fn connect<D>(
        &mut self,
        now: Instant,
        endpoint: Option<(String, D)>,
        open: impl FnOnce(D) -> Option<(S, u32)>,
    ) -> bool {
        let Some((device, endpoint)) = endpoint else {
            self.release_stream();
            return false;
        };
        if !device.is_empty() && self.running.as_ref().is_some_and(|running| running.device == device) {
            self.checked = Some(now);
            return true;
        }

        self.release_stream();
        let Some((stream, rate)) = open(endpoint) else { return false };
        // Only a fully started stream can qualify for the same-device fast path.
        self.running = Some(Running { device, stream, energy: Energy::new(rate as f32) });
        self.checked = Some(now);
        true
    }

    fn needs_check(&self, now: Instant) -> bool {
        self.checked.is_none_or(|checked| now.saturating_duration_since(checked) >= DEVICE_RECHECK)
    }

    fn sample(&mut self, drain: &mut impl FnMut(&S, &mut Energy) -> Option<()>) -> Option<[f32; 5]> {
        let running = self.running.as_mut()?;
        if drain(&running.stream, &mut running.energy).is_none() {
            self.release_stream();
            return None;
        }
        Some(running.energy.finish())
    }

    fn read<D>(
        &mut self,
        now: Instant,
        mut endpoint: impl FnMut(bool) -> Option<(String, D)>,
        open: impl Fn(D) -> Option<(S, u32)>,
        mut drain: impl FnMut(&S, &mut Energy) -> Option<()>,
    ) -> Option<[f32; 5]> {
        if self.needs_check(now) && !self.connect(now, endpoint(false), &open) {
            return None;
        }
        if let Some(levels) = self.sample(&mut drain) {
            return Some(levels);
        }
        // The failed sample already released the stream, even for the same
        // device ID. Re-enumerate and try once before the caller's backoff.
        self.connect(now, endpoint(true), open).then_some(())?;
        self.sample(&mut drain)
    }
}

fn default_endpoint(list: &mut Option<ComPtr>) -> Option<(String, ComPtr)> {
    // SAFETY: each out parameter receives one owned interface or task allocation.
    unsafe {
        if list.is_none() {
            *list = ComPtr::receive(|out| {
                CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, ptr::null_mut(), CLSCTX_ALL, &IID_IMM_DEVICE_ENUMERATOR, out.cast())
            });
        }
        let enumerator = list.as_ref()?;
        let v = enumerator.vtable::<EnumeratorVtbl>();
        let device = ComPtr::receive(|out| (v.get_default_audio_endpoint)(enumerator.0, E_RENDER, E_CONSOLE, out));
        let Some(device) = device else {
            *list = None;
            return None;
        };
        let v = device.vtable::<DeviceVtbl>();
        let name = TaskMem::receive(|out| (v.get_id)(device.0, out)).map_or_else(String::new, |id| {
            let mut len = 0;
            while len < 32768 && *id.0.add(len) != 0 { len += 1; }
            String::from_utf16_lossy(std::slice::from_raw_parts(id.0, len))
        });
        Some((name, device))
    }
}

struct Format {
    channels: usize,
    bits: usize,
    stride: usize,
    float: bool,
    rate: u32,
}

impl Format {
    fn from_wave(wave: &TaskMem<u8>) -> Option<Self> {
        // SAFETY: GetMixFormat supplies WAVEFORMATEX, with a subtype GUID
        // present when the tag and extra length describe WAVEFORMATEXTENSIBLE.
        unsafe {
            let u16_at = |at| ptr::read_unaligned(wave.0.add(at).cast::<u16>());
            let tag = u16_at(0);
            let channels = usize::from(u16_at(2));
            let bits = usize::from(u16_at(14));
            let stride = usize::from(u16_at(12));
            let rate = ptr::read_unaligned(wave.0.add(4).cast::<u32>());
            let subtype = if tag == 65534 && u16_at(16) >= 22 {
                ptr::read_unaligned(wave.0.add(24).cast::<u32>())
            } else {
                u32::from(tag)
            };
            let valid = [1, 3].contains(&subtype) && (1..=32).contains(&channels)
                && [16, 24, 32, 64].contains(&bits) && stride >= channels * bits / 8
                && (8000..=384000).contains(&rate);
            valid.then_some(Self { channels, bits, stride, float: subtype == 3, rate })
        }
    }

    // SAFETY: a non-null data pointer must hold this many frames of this format.
    unsafe fn feed(&self, data: *const u8, frames: u32, flags: u32, energy: &mut Energy) {
        for frame in 0..frames as usize {
            let mut mono = 0.0;
            if flags & BUFFER_SILENT == 0 && !data.is_null() {
                for channel in 0..self.channels {
                    // SAFETY: WASAPI holds the packet until ReleaseBuffer.
                    unsafe {
                        let p = data.add(frame * self.stride + channel * self.bits / 8);
                        mono += match (self.float, self.bits) {
                            (true, 32) => ptr::read_unaligned(p.cast::<f32>()),
                            (true, 64) => ptr::read_unaligned(p.cast::<f64>()) as f32,
                            (false, 16) => ptr::read_unaligned(p.cast::<i16>()) as f32 / 32768.0,
                            (false, 24) => (((*p as i32) | ((*p.add(1) as i32) << 8) | ((*p.add(2) as i32) << 16)) << 8 >> 8) as f32 / 8388608.0,
                            (false, 32) => ptr::read_unaligned(p.cast::<i32>()) as f32 / 2147483648.0,
                            _ => 0.0,
                        };
                    }
                }
            }
            energy.feed(mono / self.channels as f32);
        }
    }
}

struct Stream {
    // Fields are released in this order after Stop.
    capture: ComPtr,
    client: ComPtr,
    format: Format,
}

impl Stream {
    fn open(device: ComPtr) -> Option<(Self, u32)> {
        // SAFETY: this runs on the COM thread. All partial results stay
        // owned by local guards until Start succeeds.
        unsafe {
            let v = device.vtable::<DeviceVtbl>();
            let client = ComPtr::receive(|out| (v.activate)(device.0, &IID_AUDIO_CLIENT, CLSCTX_ALL, ptr::null(), out))?;
            drop(device);
            let v = client.vtable::<ClientVtbl>();
            let wave = TaskMem::receive(|out| (v.mix)(client.0, out))?;
            let format = Format::from_wave(&wave)?;
            if (v.initialize)(client.0, 0, 0x00020000, 1_000_000, 0, wave.0.cast(), ptr::null()) < 0 {
                return None;
            }
            drop(wave);
            let capture = ComPtr::receive(|out| (v.service)(client.0, &IID_AUDIO_CAPTURE, out))?;
            if (v.start)(client.0) < 0 { return None; }
            let rate = format.rate;
            Some((Self { capture, client, format }, rate))
        }
    }

    fn drain(&self, energy: &mut Energy) -> Option<()> {
        // SAFETY: the capture interface belongs to this started stream.
        unsafe {
            let v = self.capture.vtable::<CaptureVtbl>();
            loop {
                let mut count = 0;
                if (v.next)(self.capture.0, &mut count) < 0 { return None; }
                if count == 0 { return Some(()); }
                let (mut data, mut frames, mut flags) = (ptr::null_mut(), 0, 0);
                if (v.buffer)(self.capture.0, &mut data, &mut frames, &mut flags, ptr::null_mut(), ptr::null_mut()) < 0 {
                    return None;
                }
                // WASAPI allows an empty packet without a ReleaseBuffer.
                if frames == 0 { return Some(()); }
                self.format.feed(data, frames, flags, energy);
                if (v.done)(self.capture.0, frames) < 0 { return None; }
            }
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: a Stream owns a client that successfully started.
        unsafe { (self.client.vtable::<ClientVtbl>().stop)(self.client.0) };
    }
}

pub struct Spectrum {
    connection: Connection<Stream>,
    list: Option<ComPtr>,
}

impl Spectrum {
    pub fn new() -> Option<Self> {
        let mut this = Self { connection: Connection::new(), list: None };
        let endpoint = default_endpoint(&mut this.list);
        this.connection.connect(Instant::now(), endpoint, Stream::open).then_some(this)
    }

    pub fn read(&mut self) -> Option<[f32; 5]> {
        let list = &mut self.list;
        self.connection.read(Instant::now(), |after_error| {
            if after_error { *list = None; }
            default_endpoint(list)
        }, Stream::open, Stream::drain)
    }
}
/// The worker and its WASAPI stream exist only while the compact meter is active.
#[derive(Default)]
pub struct Meter {
    worker: Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<[f32; 5]>)>,
    sample: [f32; 5],
}

impl Meter {
    pub fn tick(&mut self, active: bool) -> [f32; 5] {
        use std::sync::mpsc;
        if !active {
            self.worker = None;
            self.sample = [0.0; 5];
            return self.sample;
        }
        let (_, samples) = self.worker.get_or_insert_with(|| {
            let (stop, stopped) = mpsc::channel::<()>();
            let (send, receive) = mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let _com = Com::new();
                let mut source = None;
                while matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                    if source.is_none() { source = Spectrum::new(); }
                    let levels = source.as_mut().and_then(Spectrum::read);
                    if levels.is_none() { source = None; }
                    let sample = levels.unwrap_or([0.0; 5]);
                    if matches!(send.try_send(sample), Err(mpsc::TrySendError::Disconnected(_))) { break; }
                    let delay = Duration::from_millis(if levels.is_some() { 40 } else { 500 });
                    if !matches!(stopped.recv_timeout(delay), Err(mpsc::RecvTimeoutError::Timeout)) { break; }
                }
            });
            (stop, receive)
        });
        while let Ok(sample) = samples.try_recv() { self.sample = sample; }
        self.sample
    }
}

#[cfg(test)]
mod spectrum_tests{
    use super::*;
    use std::cell::Cell;

    struct TestStream<'a>(&'a Cell<usize>);

    impl Drop for TestStream<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn failed_initialization_does_not_cache_the_new_endpoint() {
        let now = Instant::now();
        let drops = Cell::new(0);
        let mut connection = Connection::new();
        assert!(connection.connect(now, Some(("speakers".into(), ())), |()| Some((TestStream(&drops), 48000))));

        let after_switch = now + DEVICE_RECHECK;
        assert!(!connection.connect(after_switch, Some(("headset".into(), ())), |()| {
            assert_eq!(drops.get(), 1, "the old stream must be released before opening its replacement");
            let _partial_stream = TestStream(&drops);
            None
        }));
        assert_eq!(drops.get(), 2);
        assert!(connection.running.is_none());
        assert!(connection.needs_check(after_switch));

        assert!(connection.connect(after_switch, Some(("headset".into(), ())), |()| Some((TestStream(&drops), 48000))));
        assert!(connection.connect(after_switch, Some(("headset".into(), ())), |()| panic!("an active stream can be reused")));
    }

    #[test]
    fn read_error_releases_the_stream_before_an_immediate_same_device_retry() {
        let now = Instant::now();
        let drops = Cell::new(0);
        let mut connection = Connection::new();
        assert!(connection.connect(now, Some(("headset".into(), ())), |()| Some((TestStream(&drops), 48000))));

        let mut reads = 0;
        let levels = connection.read(
            now,
            |after_error| {
                assert!(after_error, "do not wait for the scheduled endpoint check");
                assert_eq!(drops.get(), 1, "release before looking for a replacement endpoint");
                Some(("headset".into(), ()))
            },
            |()| Some((TestStream(&drops), 48000)),
            |_, energy| {
                reads += 1;
                if reads == 1 {
                    // An error releasing a packet can happen after samples were read.
                    energy.feed(1.0);
                    return None;
                }
                assert_eq!(energy.frames, 0, "replacement must discard the failed packet");
                Some(())
            },
        );
        assert_eq!(reads, 2);
        assert_eq!(levels, Some([0.0; 5]));

        let mut retries = 0;
        assert_eq!(connection.read(
            now,
            |after_error| {
                assert!(after_error);
                retries += 1;
                Some(("headset".into(), ()))
            },
            |()| Some((TestStream(&drops), 48000)),
            |_, _| None,
        ), None);
        assert_eq!(retries, 1);
        assert_eq!(drops.get(), 3, "both failed streams have been released");
        assert!(connection.running.is_none());
        assert!(connection.needs_check(now));
    }

    #[test]
    fn missing_default_device_allows_recovery_when_it_reappears() {
        let now = Instant::now();
        let drops = Cell::new(0);
        let mut connection = Connection::new();
        assert!(connection.connect(now, Some(("headset".into(), ())), |()| Some((TestStream(&drops), 48000))));

        let recheck = now + DEVICE_RECHECK;
        assert_eq!(connection.read(
            recheck,
            |after_error| { assert!(!after_error); None },
            |()| panic!("there is no default device to open"),
            |_, _| panic!("do not read a stream once its endpoint disappears"),
        ), None);
        assert_eq!(drops.get(), 1);
        assert_eq!(connection.read(
            recheck,
            |_| Some(("headset".into(), ())),
            |()| Some((TestStream(&drops), 48000)),
            |_, _| Some(()),
        ), Some([0.0; 5]));
    }

    #[test]
    fn sample_rate_change_rebuilds_filter_coefficients_and_clears_history() {
        let now = Instant::now();
        let mut connection = Connection::new();
        assert!(connection.connect(now, Some(("speakers".into(), ())), |()| Some(((), 48000))));
        let old = &mut connection.running.as_mut().unwrap().energy;
        for n in 0..1920 {
            old.feed((2.0 * std::f32::consts::PI * 250.0 * n as f32 / 48000.0).sin() * 0.1);
        }
        assert!(old.finish()[1] > 0.0);
        let old_coefficient = old.filters[4].a1;

        assert!(connection.connect(now + DEVICE_RECHECK, Some(("headset".into(), ())), |()| Some(((), 44100))));
        let actual = &connection.running.as_ref().unwrap().energy;
        let expected = Energy::new(44100.0);
        assert_ne!(actual.filters[4].a1, old_coefficient);
        for (actual, expected) in actual.filters.iter().zip(expected.filters) {
            assert_eq!([actual.b0, actual.b2, actual.a1, actual.a2, actual.z1, actual.z2],
                       [expected.b0, expected.b2, expected.a1, expected.a2, expected.z1, expected.z2]);
        }
        assert_eq!(actual.sums, [0.0; 5]);
        assert_eq!(actual.frames, 0);
        assert_eq!(actual.peaks, [0.0; 5]);
        assert_eq!(actual.levels, [0.0; 5]);
    }

    #[test]
    fn silent_packets_ignore_buffer_contents_and_decay_to_zero() {
        let format = Format { channels: 1, bits: 16, stride: 2, float: false, rate: 48000 };
        let mut energy = Energy::new(format.rate as f32);
        let pcm: Vec<i16> = (0..1920).map(|n| {
            ((2.0 * std::f32::consts::PI * 250.0 * n as f32 / 48000.0).sin() * 12000.0) as i16
        }).collect();
        // SAFETY: pcm holds a frame per sample in the declared mono format.
        unsafe { format.feed(pcm.as_ptr().cast(), pcm.len() as u32, 0, &mut energy) };
        assert!(energy.finish()[1] > 0.0);

        for _ in 0..40 {
            // SAFETY: identical buffer, but WASAPI marks its contents silent.
            unsafe { format.feed(pcm.as_ptr().cast(), pcm.len() as u32, BUFFER_SILENT, &mut energy) };
            energy.finish();
        }
        assert_eq!(energy.levels, [0.0; 5]);
    }

    #[test]
    fn frequency_bands_follow_pcm_and_silence_decays(){
        for(hz,band)in [(80.0,0),(6500.0,4)]{
            let mut energy=Energy::new(48000.0);
            for n in 0..4800{energy.feed((2.0*std::f32::consts::PI*hz*n as f32/48000.0).sin()*0.1)}
            let levels=energy.finish();assert!(levels[band]>levels[4-band]+0.2,"{levels:?}");
            for _ in 0..40{for _ in 0..1920{energy.feed(0.0)}energy.finish();}
            assert!(energy.levels.iter().all(|v|*v<0.01));
        }
    }
    #[test]
    fn musical_accents_use_the_height_range_at_different_volumes(){
        let mut traces=Vec::new();
        for volume in [0.04,0.4]{
            let mut energy=Energy::new(48000.0);let mut trace=Vec::new();
            for step in 0..100{
                let envelope=if step%12<2{1.0}else{0.18};
                for frame in 0..1920{
                    let time=(step*1920+frame)as f32/48000.0;
                    energy.feed((2.0*std::f32::consts::PI*250.0*time).sin()*volume*envelope)
                }
                trace.push(energy.finish()[1]);
            }
            let low=trace.iter().copied().fold(1.0,f32::min);
            let high=trace.iter().copied().fold(0.0,f32::max);
            assert!(high>0.9&&low<0.15&&high-low>0.75,"height range {low}..{high}");
            traces.push(trace);
        }
        assert!(traces[0].iter().zip(&traces[1]).all(|(a,b)|(a-b).abs()<0.01));
    }
    #[test]
    fn small_real_changes_remain_visible_without_large_jumps(){
        let mut energy=Energy::new(48000.0);let mut trace=Vec::new();
        for step in 0..150{
            let amplitude=0.1*(1.0+0.015*(step as f32*1.3).sin());
            for frame in 0..1920{
                let time=(step*1920+frame)as f32/48000.0;
                energy.feed((2.0*std::f32::consts::PI*250.0*time).sin()*amplitude);
            }
            trace.push(energy.finish()[1]);
        }
        let changes=trace[10..].windows(2).filter(|pair|(pair[1]-pair[0]).abs()>0.001).count();
        assert!(changes>1,"real amplitude changes were frozen");
        assert!(trace[10..].windows(2).all(|pair|(pair[1]-pair[0]).abs()<0.12));
    }
    #[test]
    fn every_filter_tracks_its_frequency_and_normalizes_the_output() {
        for (band, hz) in [80.0, 250.0, 750.0, 2200.0, 6500.0].into_iter().enumerate() {
            let mut energy = Energy::new(48_000.0);
            for n in 0..4800 {
                energy.feed((2.0 * std::f32::consts::PI * hz * n as f32 / 48_000.0).sin() * 0.1);
            }
            assert!(energy.sums[band] > energy.sums.iter().enumerate()
                .filter(|(i, _)| *i != band).map(|(_, v)| *v).fold(0.0, f64::max), "{hz}: {:?}", energy.sums);
            let levels = energy.finish();
            assert!(levels.iter().all(|v| (0.0..=1.0).contains(v)), "{levels:?}");
            assert!(levels[band] > 0.9, "{hz}: {levels:?}");
        }
    }

    #[test]
    #[ignore]
    fn reads_live_loopback(){
        let _com=Com::new();let mut source=Spectrum::new().expect("default output loopback");
        let mut trace=Vec::new();
        for _ in 0..150{std::thread::sleep(std::time::Duration::from_millis(40));let bands=source.read().expect("PCM sample");trace.push(bands);assert!(bands.iter().all(|x|x.is_finite()&&(0.0..=1.0).contains(x)));}
        println!("trace {}",serde_json::to_string(&trace).unwrap());
    }
}
