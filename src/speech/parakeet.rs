//! NVIDIA Parakeet TDT 0.6B v3: features, encoder, and greedy
//! token-and-duration decoding, as the ONNX export expects.

use std::path::Path;

use ort::session::Session;
use ort::value::Tensor;

use super::{failed, session, DECODER, ENCODER, FEATURES, VOCAB};
use crate::contract::{Code, Error, Result};

/// Seconds of audio per encoder frame: 10 ms features, subsampled 8 times.
pub const FRAME_SECONDS: f64 = 0.08;
/// Encoder output width.
const HIDDEN: usize = 1024;
/// Decoder state width.
const STATE: usize = 640;
/// Most tokens emitted on one frame before moving on.
const MAX_TOKENS_PER_STEP: usize = 10;

/// A token and the encoder frames it covers, `first .. end`.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub text: String,
    pub first: usize,
    pub end: usize,
    /// How likely the model held it to be, 0 to 1.
    pub sure: f32,
}

pub struct Parakeet {
    features: Session,
    encoder: Session,
    decoder: Session,
    vocab: Vec<String>,
    blank: usize,
}

impl Parakeet {
    /// Load the model from the models folder.
    pub fn load(dir: &Path) -> Result<Parakeet> {
        // Another list of words would be read without complaint, and give other words.
        if let Some(e) = super::damaged(dir, VOCAB) {
            return Err(e);
        }
        let text = std::fs::read_to_string(dir.join(VOCAB)).map_err(|e| Error::new(Code::Io, format!("reading the model's vocab.txt: {e}")))?;
        let mut vocab: Vec<String> = Vec::new();
        for line in text.lines() {
            let (token, id) = line.rsplit_once(' ').ok_or_else(|| Error::new(Code::Corrupt, format!("vocab.txt has a bad line {line:?}")))?;
            let id: usize = id.parse().map_err(|_| Error::new(Code::Corrupt, format!("vocab.txt has a bad id in {line:?}")))?;
            if vocab.len() <= id {
                vocab.resize(id + 1, String::new());
            }
            vocab[id] = token.replace('\u{2581}', " ");
        }
        let blank = vocab.iter().position(|t| t == "<blk>").ok_or_else(|| Error::new(Code::Corrupt, "vocab.txt has no <blk> token"))?;
        Ok(Parakeet { features: session(dir, FEATURES)?, encoder: session(dir, ENCODER)?, decoder: session(dir, DECODER)?, vocab, blank })
    }

    /// The tokens of 16 kHz mono `audio`, at most about 400 s long.
    pub fn tokens(&mut self, audio: &[f32], cancelled: &dyn Fn() -> bool) -> Result<Vec<Token>> {
        let n = audio.len();
        let clock = crate::timing::start();
        let out = self
            .features
            .run(ort::inputs! {
                "waveforms" => Tensor::from_array(([1usize, n], audio.to_vec())).map_err(|e| failed("speech features input", e))?,
                "waveforms_lens" => Tensor::from_array(([1usize], vec![n as i64])).map_err(|e| failed("speech features input", e))?,
            })
            .map_err(|e| failed("computing speech features", e))?;
        let (shape, features) = out["features"].try_extract_tensor::<f32>().map_err(|e| failed("speech features", e))?;
        let frames = shape[2] as usize;
        let (_, lens) = out["features_lens"].try_extract_tensor::<i64>().map_err(|e| failed("speech features", e))?;
        let (features, length) = (features.to_vec(), lens[0]);
        drop(out);
        let clock = crate::timing::add("speech features", clock);
        let out = self
            .encoder
            .run(ort::inputs! {
                "audio_signal" => Tensor::from_array(([1usize, 128, frames], features)).map_err(|e| failed("encoder input", e))?,
                "length" => Tensor::from_array(([1usize], vec![length])).map_err(|e| failed("encoder input", e))?,
            })
            .map_err(|e| failed("running the speech encoder", e))?;
        let (shape, encoded) = out["outputs"].try_extract_tensor::<f32>().map_err(|e| failed("encoder output", e))?;
        let width = shape[2] as usize;
        let (_, lens) = out["encoded_lengths"].try_extract_tensor::<i64>().map_err(|e| failed("encoder output", e))?;
        let len = (lens[0].max(0) as usize).min(width);
        // Frame-major: frame t is encoded[t * HIDDEN ..].
        let mut frames_out = vec![0f32; len * HIDDEN];
        for c in 0..HIDDEN {
            for t in 0..len {
                frames_out[t * HIDDEN + c] = encoded[c * width + t];
            }
        }
        drop(out);
        let clock = crate::timing::add("speech encoder", clock);
        let tokens = self.decode(&frames_out, len, cancelled);
        crate::timing::add("speech decoder", clock);
        tokens
    }

    /// Greedy token-and-duration decoding over `len` encoder frames.
    fn decode(&mut self, frames: &[f32], len: usize, cancelled: &dyn Fn() -> bool) -> Result<Vec<Token>> {
        let vocab_size = self.vocab.len();
        let mut state = (vec![0f32; 2 * STATE], vec![0f32; 2 * STATE]);
        let mut tokens = Vec::new();
        let mut last = self.blank as i32;
        let (mut t, mut emitted, mut steps) = (0usize, 0usize, 0usize);
        while t < len {
            steps += 1;
            if steps % 64 == 0 && cancelled() {
                return Err(Error::new(Code::Cancelled, "cancelled: the transcription was stopped"));
            }
            let out = self
                .decoder
                .run(ort::inputs! {
                    "encoder_outputs" => Tensor::from_array(([1usize, HIDDEN, 1], frames[t * HIDDEN..(t + 1) * HIDDEN].to_vec())).map_err(|e| failed("decoder input", e))?,
                    "targets" => Tensor::from_array(([1usize, 1], vec![last])).map_err(|e| failed("decoder input", e))?,
                    "target_length" => Tensor::from_array(([1usize], vec![1i32])).map_err(|e| failed("decoder input", e))?,
                    "input_states_1" => Tensor::from_array(([2usize, 1, STATE], state.0.clone())).map_err(|e| failed("decoder input", e))?,
                    "input_states_2" => Tensor::from_array(([2usize, 1, STATE], state.1.clone())).map_err(|e| failed("decoder input", e))?,
                })
                .map_err(|e| failed("running the speech decoder", e))?;
            let (_, logits) = out["outputs"].try_extract_tensor::<f32>().map_err(|e| failed("decoder output", e))?;
            let argmax = |xs: &[f32]| xs.iter().enumerate().fold((0, f32::NEG_INFINITY), |best, (i, &x)| if x > best.1 { (i, x) } else { best }).0;
            let token = argmax(&logits[..vocab_size]);
            let step = argmax(&logits[vocab_size..]);
            if token != self.blank {
                let (_, s1) = out["output_states_1"].try_extract_tensor::<f32>().map_err(|e| failed("decoder state", e))?;
                let (_, s2) = out["output_states_2"].try_extract_tensor::<f32>().map_err(|e| failed("decoder state", e))?;
                state = (s1.to_vec(), s2.to_vec());
                let best = logits[token];
                let sure = 1.0 / logits[..vocab_size].iter().map(|x| (x - best).exp()).sum::<f32>();
                tokens.push(Token { text: self.vocab[token].clone(), first: t, end: t + step.max(1), sure });
                last = token as i32;
                emitted += 1;
            }
            if step > 0 {
                t += step;
                emitted = 0;
            } else if token == self.blank || emitted == MAX_TOKENS_PER_STEP {
                t += 1;
                emitted = 0;
            }
        }
        Ok(tokens)
    }
}

/// A word as the model gives it: the frames `first .. end` its tokens cover,
/// and how sure it was of the least sure of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub text: String,
    pub first: usize,
    pub end: usize,
    pub sure: f32,
}

/// Words from tokens: a token that starts with a space starts a word.
pub fn words(tokens: &[Token]) -> Vec<Said> {
    let mut out: Vec<Said> = Vec::new();
    for t in tokens {
        match out.last_mut() {
            Some(w) if !t.text.starts_with(' ') => {
                w.text.push_str(&t.text);
                w.end = w.end.max(t.end);
                // Of a comma it need not be sure.
                if t.text.chars().any(char::is_alphanumeric) {
                    w.sure = w.sure.min(t.sure);
                }
            }
            _ => out.push(Said { text: t.text.trim_start().to_string(), first: t.first, end: t.end, sure: t.sure }),
        }
    }
    out.retain(|w| w.text.chars().any(char::is_alphanumeric));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_join_into_words_at_spaces() {
        let t = |text: &str, first, end, sure| Token { text: text.into(), first, end, sure };
        let got = words(&[t(" Hel", 2, 3, 0.9), t("lo", 3, 5, 0.7), t(",", 5, 6, 0.2), t(" world", 8, 11, 0.8), t(" ", 12, 13, 1.0)]);
        let said = |text: &str, first, end, sure| Said { text: text.into(), first, end, sure };
        assert_eq!(got, vec![said("Hello,", 2, 6, 0.7), said("world", 8, 11, 0.8)]);
    }
}
