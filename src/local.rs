use crate::{
    locale::{Target, tr},
    ocr::Language,
};
use anyhow::{Context, Result, bail, ensure};
use ort::{session::Session, value::TensorRef};
use ring::digest::{Context as Digest, SHA256};
use sentencepiece_rs::SentencePieceProcessor;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::PathBuf,
    time::Duration,
};

struct FileSpec {
    name: &'static str,
    len: u64,
    sha: &'static str,
}
struct Pack {
    pair: &'static str,
    revision: &'static str,
    files: [FileSpec; 4],
}
static PACKS: [Pack; 3] = [
    Pack {
        pair: "ja-en",
        revision: "1a906cfaaf7c8f4193f67f5885c082aa6dbd9d16",
        files: [
            FileSpec {
                name: "source.spm",
                len: 781853,
                sha: "d0b5c3b10b5959f056ff2c86e2f2356129242ff1fc72d3a4a34d6a8c0eee4e57",
            },
            FileSpec {
                name: "vocab.json",
                len: 1622775,
                sha: "a1667b43d021e09c76f385101bd473f20b5691a12cdca7dda43e4a8daff20021",
            },
            FileSpec {
                name: "onnx/encoder_model_quantized.onnx",
                len: 50705822,
                sha: "345262b16bcdda1468b0f3380c112b7ce79f731176b4b1d21f6edd5b2ae0d25c",
            },
            FileSpec {
                name: "onnx/decoder_model_quantized.onnx",
                len: 57631042,
                sha: "ec639efdbb8dd9a5c458ab3aeeaee34402b21200eb9c24a95a32a16f0bb22d66",
            },
        ],
    },
    Pack {
        pair: "ko-en",
        revision: "d9fa1ac6008242100fecb4fff9b0a5917a1be81f",
        files: [
            FileSpec {
                name: "source.spm",
                len: 841805,
                sha: "c9496f7c2be9aecb84c751ae9f35a875915dde8e3892f652a5c76811ab2a0f49",
            },
            FileSpec {
                name: "vocab.json",
                len: 1849870,
                sha: "97197044d4803c664a37f8ca2ced9c3405b8a3df6b262a12da22d990b0d756cd",
            },
            FileSpec {
                name: "onnx/encoder_model_quantized.onnx",
                len: 52899741,
                sha: "210e1d2cb5b457cdeeffe288099cc9d1df9f13c35dc3d39fde4ba252af877380",
            },
            FileSpec {
                name: "onnx/decoder_model_quantized.onnx",
                len: 59842101,
                sha: "0c961ea33a62ea84e73c9ec94c0737e65d06b5f73a7d0398b018fbbb7262d929",
            },
        ],
    },
    Pack {
        pair: "en-ru",
        revision: "e050376e960175e8ddc5cff85025dc8436cddd68",
        files: [
            FileSpec {
                name: "source.spm",
                len: 802781,
                sha: "16bebef1389a0b8ab452772c4e35b9e605e5713f8ac7baa71ca701394eaa086d",
            },
            FileSpec {
                name: "vocab.json",
                len: 2726796,
                sha: "5cf0d95d930d8d3e783c9e2f46a72f08b43a18060dab4ddefbcb66a733efedcb",
            },
            FileSpec {
                name: "onnx/encoder_model_quantized.onnx",
                len: 51628446,
                sha: "97f28d8295d231b7da721ded06fa8c034787df2122cd8f85b904abdc4d15bd53",
            },
            FileSpec {
                name: "onnx/decoder_model_quantized.onnx",
                len: 58560874,
                sha: "7e4e602c31130176b086cd4bf31d6d08d44a6a367617e910870e0ea3e5408574",
            },
        ],
    },
];

fn route(lang: Language, target: Target) -> impl Iterator<Item = &'static Pack> {
    PACKS.iter().filter(move |pack| match pack.pair {
        "ja-en" => lang.code() == "ja",
        "ko-en" => lang == Language::Korean,
        _ => target == Target::Russian,
    })
}

impl Pack {
    fn path(&self, file: &FileSpec) -> Result<PathBuf> {
        let root = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA")?;
        Ok(PathBuf::from(root)
            .join("RustTranslate")
            .join("models")
            .join(self.pair)
            .join(self.revision)
            .join(file.name))
    }
    fn present(&self, file: &FileSpec) -> bool {
        self.path(file)
            .ok()
            .and_then(|p| fs::metadata(p).ok())
            .is_some_and(|m| m.len() == file.len)
    }
    fn verify(&self, file: &FileSpec) -> Result<()> {
        let mut reader = fs::File::open(self.path(file)?)?;
        ensure!(reader.metadata()?.len() == file.len, "Invalid file size");
        let mut digest = Digest::new(&SHA256);
        let mut buf = [0; 65536];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            digest.update(&buf[..n]);
        }
        check_hash(digest, file)
    }
}
fn check_hash(digest: Digest, file: &FileSpec) -> Result<()> {
    let hash = digest
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    ensure!(hash == file.sha, "Invalid checksum for {}", file.name);
    Ok(())
}

pub fn missing(lang: Language, target: Target) -> u64 {
    route(lang, target)
        .map(|p| {
            p.files
                .iter()
                .filter(|f| !p.present(f))
                .map(|f| f.len)
                .sum::<u64>()
        })
        .sum()
}

pub fn install(
    lang: Language,
    target: Target,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into();
    let mut total = 0;
    let mut files = Vec::new();
    for pack in route(lang, target) {
        for file in &pack.files {
            if pack.verify(file).is_err() {
                total += file.len;
                files.push((pack, file));
            }
        }
    }
    let mut done = 0;
    let mut buf = [0; 65536];
    for (pack, file) in files {
        if !progress(done, total) {
            bail!("Cancelled")
        }
        let path = pack.path(file)?;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        let url = format!(
            "https://huggingface.co/Xenova/opus-mt-{}/resolve/{}/{}",
            pack.pair, pack.revision, file.name
        );
        let mut response = agent.get(&url).call().with_context(|| file.name)?;
        let mut reader = response.body_mut().as_reader().take(file.len + 1);
        let mut digest = Digest::new(&SHA256);
        let mut length = 0;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            tmp.write_all(&buf[..n])?;
            digest.update(&buf[..n]);
            length += n as u64;
            if !progress(done + length, total) {
                bail!("Cancelled")
            }
        }
        ensure!(length == file.len, "Incomplete download");
        check_hash(digest, file)?;
        tmp.persist(&path)?;
        done += length;
    }
    Ok(())
}

struct Model {
    tokenizer: SentencePieceProcessor,
    ids: HashMap<String, i64>,
    pieces: Vec<String>,
    encoder: Session,
    decoder: Session,
}
impl Model {
    fn open(pack: &Pack) -> Result<Self> {
        for f in &pack.files {
            pack.verify(f)?;
        }
        let path = |i: usize| pack.path(&pack.files[i]);
        let tokenizer = SentencePieceProcessor::open(path(0)?)?;
        let ids: HashMap<String, i64> = serde_json::from_slice(&fs::read(path(1)?)?)?;
        let mut pieces = vec![String::new(); ids.len()];
        for (piece, id) in &ids {
            pieces[*id as usize] = piece.clone();
        }
        let load = |i| -> Result<Session> {
            Ok(Session::builder()?
                .with_intra_threads(1)?
                .with_inter_threads(1)?
                .with_intra_op_spinning(false)?
                .with_inter_op_spinning(false)?
                .with_memory_pattern(false)?
                .commit_from_file(path(i)?)?)
        };
        Ok(Self {
            tokenizer,
            ids,
            pieces,
            encoder: load(2)?,
            decoder: load(3)?,
        })
    }
    fn translate(&mut self, text: &str, active: &impl Fn() -> bool) -> Result<String> {
        let mut src: Vec<i64> = self
            .tokenizer
            .encode(text)?
            .iter()
            .map(|p| self.ids.get(p).copied().unwrap_or(1))
            .collect();
        ensure!(
            !src.is_empty() && src.len() < 512,
            crate::translate::InvalidLine
        );
        src.push(0);
        let mask = vec![1i64; src.len()];
        let attention = || TensorRef::from_array_view(([1usize, src.len()], mask.as_slice()));
        let inputs = TensorRef::from_array_view(([1usize, src.len()], src.as_slice()))?;
        let context = self
            .encoder
            .run(ort::inputs!["input_ids"=>inputs,"attention_mask"=>attention()?])?;
        let pad = self.ids["<pad>"];
        let mut ids = vec![pad];
        let mut output = String::new();
        for _ in 0..(src.len() * 3 + 8).min(96) {
            ensure!(active(), "Cancelled");
            let input = TensorRef::from_array_view(([1usize, ids.len()], ids.as_slice()))?;
            let result = self.decoder.run(ort::inputs![
                "input_ids"=>input,
                "encoder_attention_mask"=>attention()?,
                "encoder_hidden_states"=>&context[0]
            ])?;
            let (_, logits) = result[0].try_extract_tensor::<f32>()?;
            let last = &logits[logits.len() - self.pieces.len()..];
            let mut best = 0;
            for (i, &v) in last.iter().enumerate() {
                if i != pad as usize && v > last[best] {
                    best = i;
                }
            }
            if best == 0 {
                break;
            }
            if ids.len() >= 4 && ids[ids.len() - 3..] == [best as i64; 3] {
                break;
            }
            output.push_str(&self.pieces[best]);
            ids.push(best as i64);
        }
        let text = output.replace('▁', " ").trim().to_owned();
        ensure!(!text.is_empty(), crate::translate::InvalidLine);
        Ok(text)
    }
}

#[derive(Default)]
pub struct Pipeline {
    stages: Vec<(&'static str, Model)>,
}
impl Pipeline {
    pub fn translate(
        &mut self,
        lang: Language,
        target: Target,
        original: &str,
        active: &impl Fn() -> bool,
    ) -> Result<String> {
        let mut parts: Vec<String> = original
            .split_inclusive(['。', '！', '？', '?', '!'])
            .filter(|s| s.chars().any(char::is_alphanumeric))
            .map(str::to_owned)
            .collect();
        if parts.is_empty() || parts.len() > 4 {
            parts = vec![original.to_owned()];
        }
        self.stages
            .retain(|(pair, _)| route(lang, target).any(|p| p.pair == *pair));
        for pack in route(lang, target) {
            ensure!(active(), "Cancelled");
            if !self.stages.iter().any(|(name, _)| *name == pack.pair) {
                let model = Model::open(pack).context(tr(
                    "Check the model files in Settings",
                    "Проверьте файлы модели в настройках",
                ))?;
                self.stages.push((pack.pair, model));
            }
            let (_, model) = self
                .stages
                .iter_mut()
                .find(|(name, _)| *name == pack.pair)
                .unwrap();
            for text in &mut parts {
                *text = model.translate(text, active).context(tr(
                    "Could not translate locally",
                    "Ошибка локального перевода",
                ))?;
            }
        }
        Ok(parts.join(" "))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn select_only_required_packs() {
        let pairs = |lang, target| route(lang, target).map(|p| p.pair).collect::<Vec<_>>();
        assert_eq!(
            pairs(Language::Vertical, Target::Russian),
            ["ja-en", "en-ru"]
        );
        assert_eq!(pairs(Language::Japanese, Target::English), ["ja-en"]);
        assert_eq!(pairs(Language::Korean, Target::Russian), ["ko-en", "en-ru"]);
        assert_eq!(pairs(Language::Korean, Target::English), ["ko-en"]);
        assert_eq!(pairs(Language::English, Target::Russian), ["en-ru"]);
    }
    #[test]
    #[ignore = "Installs the three language packs"]
    fn install_models() {
        for lang in [Language::Vertical, Language::Korean] {
            println!("Missing {}", missing(lang, Target::Russian));
            install(lang, Target::Russian, |_, _| true).unwrap();
            assert_eq!(missing(lang, Target::Russian), 0);
        }
    }
    #[test]
    #[ignore = "Needs installed OPUS models"]
    fn offline() {
        let _scene = crate::scene::Scene::new().unwrap();
        let mut models = Pipeline::default();
        for (lang, text) in [
            (Language::English, "Wait for me!"),
            (Language::Vertical, "何をしているの？"),
            (Language::Vertical, "お姉さま"),
            (Language::Vertical, "美しすぎる"),
            (Language::Korean, "안녕하세요"),
        ] {
            let now = std::time::Instant::now();
            let result = models
                .translate(lang, Target::Russian, text, &|| true)
                .unwrap();
            println!("{:?} {text} -> {result}", now.elapsed());
            assert!(result.chars().any(|c| matches!(c, 'А'..='я')));
        }
    }
}
