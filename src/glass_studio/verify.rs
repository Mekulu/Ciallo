use super::{
    components::Confirm,
    metrics::Clock,
    render::Renderer,
    scene::{Scene, Target},
};
use std::{path::Path, time::Duration};
use windows::core::{Error, Result, HRESULT};

fn io<T>(result: std::io::Result<T>) -> Result<T> {
    result.map_err(|err| Error::new(HRESULT(0x80004005u32 as i32), err.to_string()))
}

fn advance(r: &mut Renderer, s: &mut Scene, clock: &Clock, count: usize, dt: f32) -> Result<()> {
    for _ in 0..count {
        if !super::pump() {
            return Err(Error::new(
                HRESULT(0x80004004u32 as i32),
                "Verification window closed",
            ));
        }
        r.advance(s, clock, dt)?;
    }
    Ok(())
}

fn shot(r: &mut Renderer, s: &mut Scene, clock: &Clock, folder: &Path, name: &str) -> Result<()> {
    s.dirty = true;
    advance(r, s, clock, 1, 0.0)?;
    r.gpu.screenshot(&folder.join(format!("{name}.png")))
}

pub fn run(r: &mut Renderer, s: &mut Scene, clock: &Clock, dir: &Path) -> Result<()> {
    io(std::fs::create_dir_all(dir))?;
    advance(r, s, clock, 3, 1.0 / 60.0)?;
    shot(r, s, clock, dir, "01-glass-studio")?;

    let right = s.layout.buttons[1].center();
    s.down(right);
    s.cursor([right[0] + 7.0, right[1]]);
    advance(r, s, clock, 6, 1.0 / 144.0)?;
    shot(r, s, clock, dir, "02-cohesion-bridge-and-light")?;
    s.cursor([right[0] + 108.0, right[1] + 9.0]);
    advance(r, s, clock, 10, 1.0 / 144.0)?;
    shot(r, s, clock, dir, "03-cohesion-separated")?;
    s.cursor([right[0] + 17.0, right[1]]);
    s.cursor(right);
    s.up(right, false);
    s.key_down(82, false, false);
    s.leave();
    advance(r, s, clock, 65, 1.0 / 120.0)?;
    shot(r, s, clock, dir, "04-cohesion-restored")?;

    s.tuning.dispersion = 2.35;
    s.tuning.refract = 1.6;
    s.tuning.tint = 0.8;
    shot(r, s, clock, dir, "05-bezel-seven-tap")?;
    s.key_down(82, false, false);

    let a = s.layout.action.center();
    s.down(a);
    advance(r, s, clock, 9, 1.0 / 120.0)?;
    shot(r, s, clock, dir, "06-action-droplet-merging")?;
    s.up(a, false);
    advance(r, s, clock, 42, 1.0 / 120.0)?;
    shot(r, s, clock, dir, "07-action-pending")?;
    advance(r, s, clock, 70, 1.0 / 120.0)?;
    shot(r, s, clock, dir, "08-action-success")?;
    s.action.reset();

    let tabs = s.layout.tabs;
    s.down(tabs[0].center());
    s.cursor([tabs[1].center()[0] + 30.0, tabs[1].center()[1]]);
    advance(r, s, clock, 12, 1.0 / 144.0)?;
    shot(r, s, clock, dir, "09-tabs-between-labels")?;
    s.up(tabs[2].center(), false);
    for i in [1, 0, 2, 1, 2] {
        let p = tabs[i].center();
        s.down(p);
        s.up(p, false);
        advance(r, s, clock, 1, 1.0 / 144.0)?;
    }

    let track = s.layout.slider;
    let p = track.center();
    s.down(p);
    advance(r, s, clock, 9, 1.0 / 120.0)?;
    s.cursor([track.right() - 14.0, p[1]]);
    advance(r, s, clock, 12, 1.0 / 144.0)?;
    shot(r, s, clock, dir, "10-slider-speed-stretch")?;
    s.up([track.right() - 14.0, p[1]], false);

    let track = s.layout.switch;
    let p = track.center();
    s.down(p);
    s.cursor([p[0] + 15.0, p[1]]);
    advance(r, s, clock, 13, 1.0 / 144.0)?;
    shot(r, s, clock, dir, "11-switch-drag")?;
    s.up([p[0] + 18.0, p[1]], false);

    let track = s.layout.slide;
    let p = s.slide.thumb(track).center();
    let travel = Confirm::travel(track);
    s.down(p);
    advance(r, s, clock, 13, 1.0 / 144.0)?;
    s.cursor([p[0] + travel * 0.65, p[1]]);
    advance(r, s, clock, 12, 1.0 / 144.0)?;
    shot(r, s, clock, dir, "12-slide-membrane")?;
    s.cursor([p[0] + travel + 110.0, p[1]]);
    advance(r, s, clock, 15, 1.0 / 144.0)?;
    shot(r, s, clock, dir, "13-slide-rubber-limit")?;
    s.up([p[0] + travel + 110.0, p[1]], false);
    advance(r, s, clock, 40, 1.0 / 120.0)?;
    shot(r, s, clock, dir, "14-slide-pending")?;
    advance(r, s, clock, 120, 1.0 / 144.0)?;
    shot(r, s, clock, dir, "15-slide-success")?;
    s.slide.reset();
    advance(r, s, clock, 25, 1.0 / 120.0)?;
    shot(r, s, clock, dir, "16-slide-reset")?;
    s.focus = Some(Target::Slide);
    s.key_down(32, false, false);
    advance(r, s, clock, 45, 1.0 / 120.0)?;
    s.key_up(32);

    s.background = 2;
    s.tuning.sigma = 8.5;
    s.cap_sample = true;
    s.leave();
    advance(r, s, clock, 155, 1.0 / 120.0)?;
    shot(r, s, clock, dir, "17-dark-card-frost-and-cap")?;
    s.background = 3;
    s.cap_sample = false;
    s.tuning = super::material::Tuning::default();
    shot(r, s, clock, dir, "18-white-page")?;

    let mut reports = String::new();
    use std::fmt::Write;
    writeln!(
        reports,
        "Adapter: {}\nSurface: {:?}\nDPI: {:.0}%\nMonitor: {} Hz",
        r.gpu.adapter,
        r.gpu.layers.frame.size,
        r.dpi * 100.0,
        r.hz
    )
    .unwrap();
    s.background = 0;
    s.tuning.sigma = 3.0;
    let duration = 10.0;
    benchmark(
        r,
        s,
        clock,
        duration,
        "Motion backdrop / reference material",
        &mut reports,
    )?;
    s.tuning.sigma = 8.5;
    benchmark(
        r,
        s,
        clock,
        duration,
        "Motion backdrop / Frost prepass, sigma 8.5 DIP",
        &mut reports,
    )?;
    s.background = 1;
    s.tuning = super::material::Tuning::default();
    s.leave();
    advance(r, s, clock, 300, 1.0 / 144.0)?;
    let before = (r.meter.renders, r.meter.presents);
    let idle = clock.seconds();
    while clock.seconds() - idle < 2.0 {
        advance(r, s, clock, 1, 1.0 / 144.0)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    writeln!(
        reports,
        "\nIdle {:.2} s: {} redraw(s), {} Present(s)",
        clock.seconds() - idle,
        r.meter.renders - before.0,
        r.meter.presents - before.1
    )
    .unwrap();
    io(std::fs::write(dir.join("metrics.txt"), reports))?;
    Ok(())
}

fn benchmark(
    r: &mut Renderer,
    s: &mut Scene,
    clock: &Clock,
    seconds: f64,
    name: &str,
    out: &mut String,
) -> Result<()> {
    use std::fmt::Write;
    let mut last = clock.seconds();
    let until = last + 1.0;
    while clock.seconds() < until {
        let now = clock.seconds();
        advance(r, s, clock, 1, (now - last) as f32)?;
        last = now;
    }
    let begin = clock.seconds();
    let start = (r.meter.renders, r.meter.presents);
    let mut cpu = Vec::new();
    let mut gpu = Vec::new();
    while clock.seconds() - begin < seconds {
        let now = clock.seconds();
        advance(r, s, clock, 1, (now - last) as f32)?;
        last = now;
        cpu.push(r.cpu_frame);
        if let Some(t) = r.gpu_frame {
            gpu.push(t);
        }
    }
    let elapsed = clock.seconds() - begin;
    let draws = r.meter.renders - start.0;
    let presents = r.meter.presents - start.1;
    writeln!(
        out,
        "\n{name}\n  {:.2} s  |  {} frames  |  {} presents  |  {:.2} FPS",
        elapsed,
        draws,
        presents,
        presents as f64 / elapsed
    )
    .unwrap();
    for (name, samples) in [("CPU", cpu), ("GPU", gpu)] {
        let n = samples.len();
        let [p50, p95, p99] = percentiles(samples);
        if n > 0 {
            writeln!(
                out,
                "  {name} (n={n}): p50 {p50:.3} ms, p95 {p95:.3} ms, p99 {p99:.3} ms"
            )
            .unwrap();
        } else {
            writeln!(out, "  {name}: timestamp samples unavailable").unwrap();
        }
    }
    Ok(())
}

fn percentiles(mut samples: Vec<f64>) -> [f64; 3] {
    if samples.is_empty() {
        return [f64::NAN; 3];
    }
    samples.sort_by(f64::total_cmp);
    [0.5, 0.95, 0.99].map(|p| samples[((samples.len() - 1) as f64 * p).round() as usize])
}
