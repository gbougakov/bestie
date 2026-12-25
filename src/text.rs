//! Text normalisation and fuzzy matching shared by the builder and the query engine.

/// Lowercase, strip diacritics, split on anything that is not [a-z0-9].
pub fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        let f: &str = match c {
            'a'..='z' | '0'..='9' => {
                cur.push(c);
                continue;
            }
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => "a",
            'ç' | 'ć' | 'č' => "c",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ě' | 'ę' => "e",
            'ì' | 'í' | 'î' | 'ï' | 'ī' => "i",
            'ñ' | 'ń' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => "o",
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => "u",
            'ý' | 'ÿ' => "y",
            'š' | 'ś' => "s",
            'ž' | 'ź' | 'ż' => "z",
            'ł' => "l",
            'ß' => "ss",
            'œ' => "oe",
            'æ' => "ae",
            'ĳ' => "ij",
            _ => "",
        };
        if f.is_empty() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push_str(f);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Edit distance (with transpositions) between `q` and the closest prefix of `t`, capped at k+1.
pub fn prefix_dist(q: &[u8], t: &[u8], k: usize) -> usize {
    let n = q.len();
    let mut prev2 = [0usize; 40];
    let mut prev = [0usize; 40];
    let mut cur = [0usize; 40];
    for (i, p) in prev.iter_mut().enumerate().take(n + 1) {
        *p = i;
    }
    let mut best = prev[n];
    for j in 1..=t.len().min(n + k) {
        cur[0] = j;
        let mut rowmin = cur[0];
        for i in 1..=n {
            let cost = (q[i - 1] != t[j - 1]) as usize;
            let mut v = (prev[i - 1] + cost).min(prev[i] + 1).min(cur[i - 1] + 1);
            if i > 1 && j > 1 && q[i - 1] == t[j - 2] && q[i - 2] == t[j - 1] {
                v = v.min(prev2[i - 2] + 1);
            }
            cur[i] = v;
            rowmin = rowmin.min(v);
        }
        best = best.min(cur[n]);
        if rowmin > k {
            break;
        }
        prev2 = prev;
        prev = cur;
    }
    best
}

/// Canonical form of a box number for comparison: lowercase alphanumerics, leading zeros dropped.
pub fn norm_box(s: &str) -> String {
    let t: String = s.chars().flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric()).collect();
    let z = t.trim_start_matches('0');
    if z.is_empty() && !t.is_empty() {
        "0".into()
    } else {
        z.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_fold_case_accents_and_punctuation() {
        assert_eq!(tokens("Rue de l'Église"), ["rue", "de", "l", "eglise"]);
        assert_eq!(tokens("Sint-Pietersstraat 16A"), ["sint", "pietersstraat", "16a"]);
        assert_eq!(tokens("Weißstraße, Œuvre"), ["weissstrasse", "oeuvre"]);
        assert!(tokens(" ,;- ").is_empty());
    }

    #[test]
    fn prefix_distance() {
        assert_eq!(prefix_dist(b"wets", b"wetstraat", 1), 0);
        assert_eq!(prefix_dist(b"wetsrtaat", b"wetstraat", 2), 1); // transposition
        assert_eq!(prefix_dist(b"kerkstrat", b"kerkstraat", 2), 1); // missing letter
        assert!(prefix_dist(b"wetstraat", b"kerkstraat", 2) > 2);
    }

    #[test]
    fn box_normalisation() {
        assert_eq!(norm_box("0007"), "7");
        assert_eq!(norm_box("B 12"), "b12");
        assert_eq!(norm_box("000"), "0");
        assert_eq!(norm_box(""), "");
    }
}
