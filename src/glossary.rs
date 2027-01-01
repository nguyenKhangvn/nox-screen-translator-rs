use regex::Regex;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub struct Glossary {
    entries: Vec<(String, String)>,
}

impl Default for Glossary {
    fn default() -> Self {
        let defaults = [
            ("秦川", "Tần Xuyên"),
            ("叶书兰", "Diệp Thư Lan"),
            ("叶舒兰", "Diệp Thư Lan"),
            ("萧明月", "Tiêu Minh Nguyệt"),
            ("苏曼玉", "Tô Mạn Ngọc"),
            ("苏总", "Tô tổng"),
            ("苏阿姨", "dì Tô"),
            ("苏氏", "Tô thị"),
            ("钱老", "Tiền lão"),
            ("方顾问", "Cố vấn Phương"),
            ("陈林", "Trần Lâm"),
            ("孟老板", "ông chủ Mạnh"),
            ("林齐渊", "Lâm Tề Uyên"),
            ("墨兰图", "Mặc Lan Đồ"),
            ("天海", "Thiên Hải"),
            ("京都", "Kinh Đô"),
            ("大头贴", "ảnh dán Purikura"),
            ("转正", "chuyển chính thức"),
        ];
        let mut entries: Vec<(String, String)> = defaults
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        entries.sort_by(|a, b| b.0.chars().count().cmp(&a.0.chars().count()));
        Self { entries }
    }
}

impl Glossary {
    pub fn load_from_file(path: &Path) -> Self {
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) {
                let mut entries: Vec<(String, String)> = map.into_iter().collect();
                entries.sort_by(|a, b| b.0.chars().count().cmp(&a.0.chars().count()));
                return Self { entries };
            }
        }
        Self::default()
    }

    /// Replace known names with tokens before calling the translator.
    pub fn mask(&self, text: &str) -> (String, Vec<(usize, String)>) {
        let mut out = text.to_string();
        let mut mapping = Vec::new();
        for (idx, (src, dst)) in self.entries.iter().enumerate() {
            if out.contains(src.as_str()) {
                let token = format!("__G{idx}__");
                out = out.replace(src.as_str(), &token);
                mapping.push((idx, dst.clone()));
            }
        }
        (out, mapping)
    }

    /// Restore tokens even if the translator alters casing or underscores (`_G 0_`, `g0`, etc.).
    pub fn unmask(&self, text: &str, mapping: &[(usize, String)]) -> String {
        let mut out = text.to_string();
        for (idx, dst) in mapping {
            let pattern = format!(r"(?i)[_\s]*G\s*{idx}[_\s]*");
            if let Ok(re) = Regex::new(&pattern) {
                out = re.replace_all(&out, format!(" {dst} ")).into_owned();
            }
        }
        if let Ok(spaces) = Regex::new(r" {2,}") {
            out = spaces.replace_all(&out, " ").into_owned();
        }
        out.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_and_restores_mangled_tokens() {
        let g = Glossary::default();
        let (masked, map) = g.mask("秦川和叶书兰在一起");
        assert!(masked.contains("__G"));
        let mangled = masked
            .replace("__G0__", "_G 0_")
            .replace("__G1__", "g1")
            .replace("__G", "g ");
        let restored = g.unmask(&mangled, &map);
        assert!(restored.contains("Tần Xuyên"));
        assert!(restored.contains("Diệp Thư Lan"));
    }
}
