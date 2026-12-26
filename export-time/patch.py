"""Two changes to src/render.rs of an engine that is measured, and never shipped.

1. The clock no longer holds the drawing up. Reading the card's own times waited until the card had
   nothing left to do, the next frame included, so with TOMADA_TIMING=1 no two frames overlapped and
   the wait was counted as copying.
2. TOMADA_STAND_IN=<raw RGB frames>: a card that takes no time. Everything is prepared as ever, no
   picture is uploaded, the card is given nothing to do, and the pixels that go on are those of the file,
   so that the encoder and the cache have real pictures to work on.
"""
import sys

def sub(s, a, b):
    assert s.count(a) == 1, (s.count(a), a)
    return s.replace(a, b)

p = sys.argv[1] + "/src/render.rs"
s = open(p, encoding="utf-8").read()
if "submitted: wgpu::SubmissionIndex, period" not in s:
    s = sub(s, "WaitForSubmissionIndex(submitted));", "WaitForSubmissionIndex(submitted.clone()));")
    s = sub(s, """submitted.clone()));
        mapped.recv()""", """submitted.clone()));
        self.sound()?;
        mapped.recv()""") if """submitted.clone()));
        mapped.recv()""" in s else s
    s = sub(s, """        if let Some(marks) = &marks {
            marks.report(&self.device, self.queue.get_timestamp_period());
        }
""", "")
    s = sub(s, """        crate::timing::add("cpu: copy the frame out as RGB", clock);
""", """        crate::timing::add("cpu: copy the frame out as RGB", clock);
        if let Some(marks) = &marks {
            marks.report(&self.device, submitted, self.queue.get_timestamp_period());
        }
""")
    s = sub(s, "fn report(&self, device: &wgpu::Device, period: f32) {", "fn report(&self, device: &wgpu::Device, submitted: wgpu::SubmissionIndex, period: f32) {")
    s = sub(s, """        self.read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::Maintain::Wait);
""", """        self.read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
""")
# Nothing is waited for or mapped: Windows' software card takes 30 ms and more to answer about one row.
s = sub(s, """        let _ = self.device.poll(wgpu::Maintain::WaitForSubmissionIndex(submitted.clone()));
        self.sound()?;
        mapped.recv()""", """        if let Some(frames) = stand_in().filter(|_| !rgba) {
            static AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            static RGBA: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
            let _ = self.device.poll(wgpu::Maintain::Poll);
            self.sound()?;
            let clock = crate::timing::add("gpu: wait for the frame", clock);
            let size = (w * h * 3) as usize;
            let mut rgb = vec![0u8; size];
            // The work of copying a frame out, on one that is not looked at.
            let data = RGBA.get_or_init(|| vec![7; (row * h) as usize]);
            for (row, out) in data.chunks_exact(row as usize).zip(rgb.chunks_exact_mut((w * 3) as usize)) {
                for (px, o) in row[..(w * 4) as usize].chunks_exact(4).zip(out.chunks_exact_mut(3)) {
                    o.copy_from_slice(&px[..3]);
                }
            }
            std::hint::black_box(&rgb);
            let at = AT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % (frames.len() / size) * size;
            rgb.copy_from_slice(&frames[at..at + size]);
            crate::timing::add("cpu: copy the frame out as RGB", clock);
            self.pools.push(used);
            return Ok(rgb);
        }
        let _ = self.device.poll(wgpu::Maintain::WaitForSubmissionIndex(submitted.clone()));
        self.sound()?;
        mapped.recv()""")
# It counts as a graphics card, and takes the pictures in no time either: software uploads them slowly on Windows.
s = sub(s, "software: info.device_type == wgpu::DeviceType::Cpu,", "software: info.device_type == wgpu::DeviceType::Cpu && stand_in().is_none(),")
import re
if "yuv_pass" in s:
    s = sub(s, "|to: &wgpu::Texture, bytes: &[u8], row: u32| queue.write_texture(", "|to: &wgpu::Texture, bytes: &[u8], row: u32| if stand_in().is_none() { queue.write_texture(")
    s = sub(s, "layout(row, to.height()), to.size());", "layout(row, to.height()), to.size()) };")
    # It is quick, though the card behind it is a processor.
    s = sub(s, "yuv_pass::trial(&self.card, timed)", "yuv_pass::trial(&self.card, timed && stand_in().is_none())")
else:
    upload = "queue.write_texture(whole(&src), &img.data,"
    assert s.count(upload) == 2, s.count(upload)
    s = s.replace(upload, "if stand_in().is_none() { " + upload)
    s, n = re.subn(r"(if stand_in\(\)\.is_none\(\) \{ queue\.write_texture\(whole\(&src\).*?\);)\n", r"\1 }\n", s)
    assert n == 2, n
s = sub(s, """        let commands = enc.finish();
        self.sound()?;
        let submitted = queue.submit([commands]);
""", """        if stand_in().is_some() {
            drop(enc.finish());
            enc = device.create_command_encoder(&Default::default());
        }
        let commands = enc.finish();
        self.sound()?;
        let submitted = queue.submit([commands]);
""")
s = sub(s, """        readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
""", """        if stand_in().is_none() {
            readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        }
""")
s = sub(s, "/// With `TOMADA_TIMING`, the card's own clock", """fn stand_in() -> Option<&'static Vec<u8>> {
    static FRAMES: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    FRAMES.get_or_init(|| std::env::var("TOMADA_STAND_IN").ok().map(|f| std::fs::read(f).expect("the frames of the stand-in"))).as_ref()
}

/// With `TOMADA_TIMING`, the card's own clock""")
open(p, "w", encoding="utf-8", newline="").write(s)
