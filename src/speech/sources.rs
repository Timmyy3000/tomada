//! Where every speech file comes from, pinned by commit and SHA-256. This
//! is the one table to change to mirror the files elsewhere.

/// One file to download: where it is kept in the models folder, where it
/// comes from, and what it must be.
pub struct Source {
    /// The path in the models folder, with `/` between parts.
    pub path: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

macro_rules! parakeet {
    ($file:literal) => {
        concat!("https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/2b137ccbd5ba5421c1e1391a227af0ab94a9beb5/", $file)
    };
}
macro_rules! silero {
    ($file:literal) => {
        concat!("https://huggingface.co/istupakov/silero-vad-onnx/resolve/4eb445749f1adca3812a6a971e870c7d344d733d/", $file)
    };
}
#[allow(unused_macros)]
macro_rules! ort {
    ($file:literal) => {
        concat!("https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/", $file)
    };
}

/// NVIDIA Parakeet TDT 0.6B v3, the ONNX export onnx-asr uses, fp32.
pub const PARAKEET_TDT_V3: &[Source] = &[
    Source { path: "parakeet-tdt-0.6b-v3/config.json", url: parakeet!("config.json"), sha256: "eaab520009b972fb278a2ecdadb80661031aac7d14cda8b23b6a89eefe1ddd1c", bytes: 221 },
    Source { path: "parakeet-tdt-0.6b-v3/vocab.txt", url: parakeet!("vocab.txt"), sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d", bytes: 93_939 },
    Source { path: "parakeet-tdt-0.6b-v3/nemo128.onnx", url: parakeet!("nemo128.onnx"), sha256: "52a876971ab68a567d3654ae5790234601146ca2808381204e00fdc5b99a3c07", bytes: 138_778 },
    Source { path: "parakeet-tdt-0.6b-v3/decoder_joint-model.onnx", url: parakeet!("decoder_joint-model.onnx"), sha256: "71908bef686a06e9be1c75479cc9137bd577709ad1384bd197e432c1dc1da583", bytes: 72_520_894 },
    Source { path: "parakeet-tdt-0.6b-v3/encoder-model.onnx", url: parakeet!("encoder-model.onnx"), sha256: "81107a685fe531b58219307cc59d10028d9253c65eade7aafac4f5c1827c86e9", bytes: 3_410_015 },
    Source { path: "parakeet-tdt-0.6b-v3/encoder-model.onnx.data", url: parakeet!("encoder-model.onnx.data"), sha256: "81b62fa5b3f59c1efa380f7f8cf7ad58b524b77b1a7a4885b0f215212d0fc949", bytes: 2_476_376_064 },
];

/// Silero VAD, the export onnx-asr uses.
pub const SILERO_VAD: &[Source] = &[Source { path: "silero-vad/silero_vad.onnx", url: silero!("silero_vad.onnx"), sha256: "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31", bytes: 2_204_103 }];

/// ONNX Runtime 1.23.2 for the CPU, as Microsoft publishes it for this
/// platform: an archive unpacked into `onnxruntime-1.23.2-cpu`, and where
/// the library is in it.
pub struct Runtime {
    pub archive: Source,
    pub library: &'static str,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const RUNTIME_CPU: Option<Runtime> = Some(Runtime {
    archive: Source { path: "onnxruntime-1.23.2-cpu/onnxruntime-linux-x64-1.23.2.tgz", url: ort!("onnxruntime-linux-x64-1.23.2.tgz"), sha256: "1fa4dcaef22f6f7d5cd81b28c2800414350c10116f5fdd46a2160082551c5f9b", bytes: 8_309_231 },
    library: "onnxruntime-1.23.2-cpu/onnxruntime-linux-x64-1.23.2/lib/libonnxruntime.so.1.23.2",
});

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub const RUNTIME_CPU: Option<Runtime> = Some(Runtime {
    archive: Source { path: "onnxruntime-1.23.2-cpu/onnxruntime-win-x64-1.23.2.zip", url: ort!("onnxruntime-win-x64-1.23.2.zip"), sha256: "0b38df9af21834e41e73d602d90db5cb06dbd1ca618948b8f1d66d607ac9f3cd", bytes: 78_127_794 },
    library: "onnxruntime-1.23.2-cpu/onnxruntime-win-x64-1.23.2/lib/onnxruntime.dll",
});

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const RUNTIME_CPU: Option<Runtime> = Some(Runtime {
    archive: Source { path: "onnxruntime-1.23.2-cpu/onnxruntime-osx-arm64-1.23.2.tgz", url: ort!("onnxruntime-osx-arm64-1.23.2.tgz"), sha256: "b4d513ab2b26f088c66891dbbc1408166708773d7cc4163de7bdca0e9bbb7856", bytes: 9_999_931 },
    library: "onnxruntime-1.23.2-cpu/onnxruntime-osx-arm64-1.23.2/lib/libonnxruntime.1.23.2.dylib",
});

#[cfg(not(any(all(target_os = "linux", target_arch = "x86_64"), all(target_os = "windows", target_arch = "x86_64"), all(target_os = "macos", target_arch = "aarch64"))))]
pub const RUNTIME_CPU: Option<Runtime> = None;
