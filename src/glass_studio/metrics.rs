use std::{collections::VecDeque, ffi::c_void, mem::size_of};
use windows::Win32::Graphics::Direct3D11::*;

#[link(name = "kernel32")]
extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}

pub struct Clock {
    frequency: f64,
    start: i64,
}

impl Clock {
    pub fn new() -> Self {
        let mut frequency = 0;
        unsafe {
            QueryPerformanceFrequency(&mut frequency);
        }
        Self {
            frequency: frequency.max(1) as f64,
            start: Self::ticks(),
        }
    }

    fn ticks() -> i64 {
        let mut value = 0;
        unsafe {
            QueryPerformanceCounter(&mut value);
        }
        value
    }

    pub fn seconds(&self) -> f64 {
        (Self::ticks() - self.start) as f64 / self.frequency
    }
}

struct Sample {
    disjoint: ID3D11Query,
    first: ID3D11Query,
    last: ID3D11Query,
    pending: bool,
}

pub struct GpuTimer {
    samples: Vec<Sample>,
    head: usize,
    reading: usize,
}

impl GpuTimer {
    pub fn new(device: &ID3D11Device) -> windows::core::Result<Self> {
        let query = |kind| {
            let mut value = None;
            unsafe {
                device.CreateQuery(
                    &D3D11_QUERY_DESC {
                        Query: kind,
                        MiscFlags: 0,
                    },
                    Some(&mut value),
                )?;
            }
            Ok::<_, windows::core::Error>(value.unwrap())
        };
        let mut samples = Vec::new();
        for _ in 0..8 {
            samples.push(Sample {
                disjoint: query(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
                first: query(D3D11_QUERY_TIMESTAMP)?,
                last: query(D3D11_QUERY_TIMESTAMP)?,
                pending: false,
            });
        }
        Ok(Self {
            samples,
            head: 0,
            reading: 0,
        })
    }

    pub fn begin(&self, context: &ID3D11DeviceContext) -> bool {
        let sample = &self.samples[self.head];
        if sample.pending {
            return false;
        }
        unsafe {
            context.Begin(&sample.disjoint);
            context.End(&sample.first);
        }
        true
    }

    pub fn end(&mut self, context: &ID3D11DeviceContext, started: bool) {
        if !started {
            return;
        }
        let sample = &mut self.samples[self.head];
        unsafe {
            context.End(&sample.last);
            context.End(&sample.disjoint);
        }
        sample.pending = true;
        self.head = (self.head + 1) % self.samples.len();
    }

    pub fn poll(&mut self, context: &ID3D11DeviceContext) -> Option<f64> {
        let sample = &mut self.samples[self.reading];
        if !sample.pending {
            return None;
        }
        let mut window = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let flag = D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32;
        unsafe {
            context
                .GetData(
                    &sample.disjoint,
                    Some(
                        (&mut window as *mut D3D11_QUERY_DATA_TIMESTAMP_DISJOINT).cast::<c_void>(),
                    ),
                    size_of::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>() as u32,
                    flag,
                )
                .ok()?;
        }
        // The bindings collapse S_FALSE to Ok. A pending query leaves the zero sentinel intact.
        if window.Frequency == 0 {
            return None;
        }
        let mut first = 0u64;
        let mut last = 0u64;
        if !window.Disjoint.as_bool() {
            unsafe {
                context
                    .GetData(
                        &sample.first,
                        Some((&mut first as *mut u64).cast::<c_void>()),
                        8,
                        flag,
                    )
                    .ok()?;
                context
                    .GetData(
                        &sample.last,
                        Some((&mut last as *mut u64).cast::<c_void>()),
                        8,
                        flag,
                    )
                    .ok()?;
            }
        }
        sample.pending = false;
        self.reading = (self.reading + 1) % self.samples.len();
        (last > first).then(|| (last - first) as f64 * 1000.0 / window.Frequency as f64)
    }
}

#[derive(Default)]
pub struct Meter {
    history: VecDeque<f64>,
    pub renders: u64,
    pub presents: u64,
    pub cpu_ms: f64,
    pub gpu_ms: Option<f64>,
}

impl Meter {
    pub fn record(&mut self, at: f64, cpu_ms: f64) {
        self.renders += 1;
        self.presents += 1;
        self.cpu_ms = if self.renders == 1 {
            cpu_ms
        } else {
            0.9 * self.cpu_ms + 0.1 * cpu_ms
        };
        self.history.push_back(at);
        while self.history.front().is_some_and(|first| at - first > 1.0) {
            self.history.pop_front();
        }
    }

    pub fn fps(&self) -> f64 {
        match (self.history.front(), self.history.back()) {
            (Some(a), Some(b)) if b - a >= 0.05 => (self.history.len() - 1) as f64 / (b - a),
            _ => 0.0,
        }
    }

    pub fn gpu(&mut self, sample: Option<f64>) {
        if let Some(ms) = sample {
            self.gpu_ms = Some(self.gpu_ms.map_or(ms, |prev| 0.9 * prev + 0.1 * ms));
        }
    }
}
