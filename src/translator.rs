use anyhow::{anyhow, Result};
use lru::LruCache;
use reqwest::blocking::Client;
use serde_json::Value;
use std::num::NonZeroUsize;
use std::time::Duration;

use crate::config::SourceLang;
use crate::glossary::Glossary;

pub struct Translator {
    client: Client,
    cache: LruCache<(String, String), String>,
    glossary: Glossary,
}

impl Translator {
    pub fn new(glossary: Glossary) -> Result<Self> {
        let client = Client::builder()
            .pool_max_idle_per_host(2)
            .tcp_keepalive(Duration::from_secs(30))
            .timeout(Duration::from_secs(5))
            .user_agent("Mozilla/5.0")
            .build()?;
        let cap = NonZeroUsize::new(5000).expect("non-zero");
        Ok(Self {
            client,
            cache: LruCache::new(cap),
            glossary,
        })
    }

    pub fn translate(&mut self, text: &str, lang: SourceLang) -> Result<String> {
        let clean = text.trim();
        if clean.is_empty() {
            return Ok(String::new());
        }
        let key = (lang.code().to_string(), clean.to_string());
        if let Some(cached) = self.cache.get(&key) {
            return Ok(cached.clone());
        }

        let (masked, map) = if lang == SourceLang::Chinese {
            self.glossary.mask(clean)
        } else {
            (clean.to_string(), Vec::new())
        };

        let encoded = urlencoding::encode(&masked);
        let raw_vi = match self.call_primary(lang.code(), &encoded) {
            Ok(v) => v,
            Err(_) => self.call_fallback(lang.code(), &encoded)?,
        };
        let vi = if map.is_empty() {
            raw_vi
        } else {
            self.glossary.unmask(&raw_vi, &map)
        };
        self.cache.put(key, vi.clone());
        Ok(vi)
    }

    fn call_primary(&self, sl: &str, encoded_q: &str) -> Result<String> {
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl={sl}&tl=vi&dt=t&q={encoded_q}"
        );
        let data: Value = self.client.get(url).send()?.error_for_status()?.json()?;
        let segs = data
            .get(0)
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow!("Unexpected response format"))?;
        let mut out = String::new();
        for seg in segs {
            if let Some(part) = seg.get(0).and_then(|v| v.as_str()) {
                out.push_str(part);
            }
        }
        Ok(out)
    }

    fn call_fallback(&self, sl: &str, encoded_q: &str) -> Result<String> {
        let url = format!(
            "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl={sl}&tl=vi&q={encoded_q}"
        );
        let data: Value = self.client.get(url).send()?.error_for_status()?.json()?;
        if let Some(first) = data.get(0).and_then(|v| v.as_str()) {
            Ok(first.to_string())
        } else {
            Err(anyhow!("Fallback translator returned unexpected payload"))
        }
    }
}
