//! Letras: busca no LRCLIB (https://lrclib.net, aberto e sem chave) e no lyrics.ovh, guarda no
//! computador e publica no LRCLIB as letras que a pessoa sincroniza no Halo.

use crate::media::Track;
use std::time::Duration;

const API: &str = "https://lrclib.net/api";
/// Permite apontar para outro servidor compatível (útil para testes).
fn api() -> String {
    std::env::var("HALO_LYRICS_API").unwrap_or_else(|_| API.to_owned())
}

#[derive(Debug, PartialEq)]
pub struct Lyrics {
    /// (segundos, texto), em ordem.
    pub lines: Vec<(f32, String)>,
    /// `false` quando a letra veio sem tempos e foi espalhada pela duração da música.
    pub synced: bool,
    /// De onde veio (mostrado nas Preferências).
    pub source: String,
}

impl Lyrics {
    /// Índice da linha que está sendo cantada em `pos` segundos.
    pub fn line_at(&self, pos: f32) -> Option<usize> {
        let i = self.lines.partition_point(|(t, _)| *t <= pos);
        i.checked_sub(1)
    }

    /// Quando começa a próxima linha (para saber quando redesenhar).
    pub fn next_change(&self, pos: f32) -> Option<f32> {
        self.lines.iter().map(|(t, _)| *t).find(|t| *t > pos)
    }

    /// Só o texto, uma linha por verso (para começar a sincronizar a partir dele).
    pub fn plain_text(&self) -> String {
        self.lines.iter().map(|(_, l)| l.as_str()).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n")
    }
}

/// Converte para o formato LRC (`[mm:ss.cc] texto`).
pub fn to_lrc(lines: &[(f32, String)]) -> String {
    lines
        .iter()
        .map(|(t, l)| {
            let cs = (t.max(0.0) * 100.0).round() as u32;
            format!("[{:02}:{:02}.{:02}] {}", cs / 6000, (cs / 100) % 60, cs % 100, l)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// O que buscar.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Aceita letra sem tempos (fica com o tempo aproximado).
    pub plain: bool,
}

/// Lê o formato LRC: linhas como `[01:23.45] texto`, podendo ter várias marcas de tempo.
pub fn parse_lrc(text: &str) -> Vec<(f32, String)> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            rest = stripped[end + 1..].trim_start();
            if let Some((m, s)) = tag.split_once(':')
                && let (Ok(m), Ok(s)) = (m.trim().parse::<f32>(), s.trim().parse::<f32>())
            {
                times.push(m * 60.0 + s);
            }
        }
        for t in times {
            lines.push((t, rest.to_owned()));
        }
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines
}

/// Espalha uma letra sem tempos pela música: cada linha ganha um tempo proporcional ao tamanho
/// dela, entre ~8% e ~92% da duração (pula introdução e final). Fica aproximado, mas acompanha.
pub fn approximate(text: &str, duration: Option<f32>) -> Vec<(f32, String)> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let duration = duration.filter(|d| *d > 30.0).unwrap_or(210.0);
    let (start, end) = (duration * 0.08, duration * 0.92);
    // Peso mínimo para linhas curtas ("Oh!") não passarem rápido demais.
    let weight = |l: &str| (l.chars().count() as f32).max(12.0);
    let total: f32 = lines.iter().map(|l| weight(l)).sum();
    let mut t = start;
    lines
        .into_iter()
        .map(|l| {
            let at = t;
            t += (end - start) * weight(l) / total;
            (at, l.to_owned())
        })
        .collect()
}

/// Tira do título o que atrapalha a busca: "(Ao Vivo)", "[Official Video]", "- Remastered 2011", "feat. X"…
pub fn clean_title(title: &str) -> String {
    const NOISE: &[&str] = &[
        "ao vivo", "live", "remaster", "official", "oficial", "video", "vídeo", "clipe", "lyric", "letra",
        "audio", "áudio", "visualizer", "feat", "ft.", "with ", "part.", "participação", "versão", "version",
        "radio edit", "explicit", "hd", "4k", "mv",
    ];
    let mut out = String::new();
    let mut chars = title.chars().peekable();
    // Remove grupos entre () ou [] que tenham alguma palavra de "ruído".
    while let Some(c) = chars.next() {
        if c == '(' || c == '[' {
            let close = if c == '(' { ')' } else { ']' };
            let inner: String = chars.by_ref().take_while(|&x| x != close).collect();
            let low = inner.to_lowercase();
            if !NOISE.iter().any(|n| low.contains(n)) {
                out.push(c);
                out.push_str(&inner);
                out.push(close);
            }
        } else {
            out.push(c);
        }
    }
    // " - Ao Vivo", " - Remastered 2011", " feat. Fulano" no fim.
    let mut s = out.trim().to_owned();
    if let Some((head, tail)) = s.rsplit_once(" - ")
        && NOISE.iter().any(|n| tail.to_lowercase().contains(n))
    {
        s = head.trim().to_owned();
    }
    for sep in [" feat. ", " feat ", " ft. ", " Feat. ", " Ft. "] {
        if let Some((head, _)) = s.split_once(sep) {
            s = head.trim().to_owned();
        }
    }
    s
}

/// Limpa nomes de canal do YouTube ("FulanoVEVO", "Fulano - Topic", "Fulano Oficial").
fn clean_artist(artist: &str) -> String {
    let mut a = artist.trim().to_owned();
    for suffix in [" - Topic", " - Tema", "VEVO", " Oficial", " Official", " Official Channel", " Canal Oficial"] {
        if let Some(stripped) = a.strip_suffix(suffix) {
            a = stripped.trim().to_owned();
        }
    }
    a
}

/// Pares (artista, música) para tentar, do mais fiel ao mais solto.
pub fn candidates(track: &Track) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut push = |a: &str, t: &str| {
        let (a, t) = (a.trim().to_owned(), t.trim().to_owned());
        if !t.is_empty() && !out.contains(&(a.clone(), t.clone())) {
            out.push((a, t));
        }
    };
    let artist = clean_artist(&track.artist);
    let title = clean_title(&track.title);
    push(&track.artist, &track.title);
    push(&artist, &title);
    // Título no formato "Artista - Música" (vídeos do YouTube, rádios).
    if let Some((a, t)) = title.split_once(" - ") {
        push(&clean_artist(a), &clean_title(t));
    }
    // Só o primeiro artista ("A, B & C" → "A").
    let first = artist.split([',', '&', ';']).next().unwrap_or("").split(" e ").next().unwrap_or("").trim().to_owned();
    if first != artist {
        push(&first, &title);
    }
    out
}

/// Busca a letra: primeiro a guardada no computador (inclusive as que a pessoa sincronizou),
/// depois o LRCLIB e, sem letra sincronizada, o lyrics.ovh. O resultado fica guardado.
pub fn fetch(track: &Track, opts: &Options) -> Option<Lyrics> {
    if track.title.trim().is_empty() {
        return None;
    }
    match store::load(track) {
        Some(store::Saved::Lyrics(l)) => return Some(l).filter(|l| l.synced || opts.plain),
        Some(store::Saved::Nothing) => return None,
        None => {}
    }
    let found = fetch_online(track);
    match &found {
        Some(l) => store::save(track, l, false),
        None => store::save_nothing(track),
    }
    found.filter(|l| l.synced || opts.plain)
}

fn fetch_online(track: &Track) -> Option<Lyrics> {
    let agent = crate::http::agent(Duration::from_secs(8));
    let tries = candidates(track);
    let mut plain: Option<Lyrics> = None;
    let keep_plain = |text: String, source: &str, plain: &mut Option<Lyrics>| {
        if plain.is_none() {
            *plain = Some(Lyrics { lines: approximate(&text, track.duration), synced: false, source: source.to_owned() });
        }
    };

    for (artist, title) in &tries {
        match lrclib(&agent, track, artist, title) {
            Found::Synced(lines) => return Some(Lyrics { lines, synced: true, source: "LRCLIB".into() }),
            Found::Plain(text) => keep_plain(text, "LRCLIB", &mut plain),
            Found::Nothing => {}
        }
    }
    // Busca por texto livre ("artista música"), que acha nomes escritos de outro jeito.
    if let Some((artist, title)) = tries.get(1).or(tries.first()) {
        match lrclib_query(&agent, &format!("{artist} {title}"), artist) {
            Found::Synced(lines) => return Some(Lyrics { lines, synced: true, source: "LRCLIB".into() }),
            Found::Plain(text) => keep_plain(text, "LRCLIB", &mut plain),
            Found::Nothing => {}
        }
    }
    if plain.is_none() {
        for (artist, title) in &tries {
            if let Some(text) = lyrics_ovh(&agent, artist, title) {
                keep_plain(text, "lyrics.ovh", &mut plain);
                break;
            }
        }
    }
    plain.filter(|l| !l.lines.is_empty())
}

enum Found {
    Synced(Vec<(f32, String)>),
    Plain(String),
    Nothing,
}

fn read(req: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Option<String> {
    req.call().ok().and_then(|mut r| r.body_mut().read_to_string().ok())
}

fn lrclib(agent: &ureq::Agent, track: &Track, artist: &str, title: &str) -> Found {
    // 1) Busca exata (mais rápida e precisa).
    let mut req = agent.get(format!("{}/get", api())).query("track_name", title).query("artist_name", artist);
    if !track.album.is_empty() {
        req = req.query("album_name", &track.album);
    }
    if let Some(d) = track.duration {
        req = req.query("duration", (d.round() as u32).to_string());
    }
    let best = read(req).and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok()).map(|v| from_value(&v)).unwrap_or(Found::Nothing);
    if matches!(best, Found::Synced(_)) {
        return best;
    }
    // 2) Busca aproximada: o primeiro resultado sincronizado, senão o primeiro com letra.
    let req = agent.get(format!("{}/search", api())).query("track_name", title).query("artist_name", artist);
    pick(read(req), best, None)
}

/// Busca por texto livre; só aceita resultados do mesmo artista (sem acento e caixa).
fn lrclib_query(agent: &ureq::Agent, q: &str, artist: &str) -> Found {
    let req = agent.get(format!("{}/search", api())).query("q", q);
    pick(read(req), Found::Nothing, Some(artist))
}

fn pick(body: Option<String>, mut best: Found, artist: Option<&str>) -> Found {
    let Some(results) = body.and_then(|b| serde_json::from_str::<Vec<serde_json::Value>>(&b).ok()) else { return best };
    for v in &results {
        if let Some(a) = artist {
            let theirs = v.get("artistName").and_then(|x| x.as_str()).unwrap_or("");
            if !same_name(theirs, a) {
                continue;
            }
        }
        match from_value(v) {
            synced @ Found::Synced(_) => return synced,
            Found::Plain(p) if !matches!(best, Found::Plain(_)) => best = Found::Plain(p),
            _ => {}
        }
    }
    best
}

/// Compara nomes ignorando acentos, caixa e pontuação ("Legião Urbana" = "legiao urbana").
pub fn same_name(a: &str, b: &str) -> bool {
    let norm = |s: &str| -> String {
        s.chars()
            .map(|c| match c {
                'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
                'é' | 'ê' | 'è' | 'É' | 'Ê' => 'e',
                'í' | 'Í' => 'i',
                'ó' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ô' | 'Õ' => 'o',
                'ú' | 'ü' | 'Ú' => 'u',
                'ç' | 'Ç' => 'c',
                c => c.to_ascii_lowercase(),
            })
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    let (a, b) = (norm(a), norm(b));
    !a.is_empty() && (a == b || a.contains(&b) || b.contains(&a))
}

fn from_value(v: &serde_json::Value) -> Found {
    if v.get("instrumental").and_then(|x| x.as_bool()) == Some(true) {
        return Found::Nothing;
    }
    if let Some(s) = v.get("syncedLyrics").and_then(|x| x.as_str()) {
        let lines = parse_lrc(s);
        if !lines.is_empty() {
            return Found::Synced(lines);
        }
    }
    match v.get("plainLyrics").and_then(|x| x.as_str()) {
        Some(p) if !p.trim().is_empty() => Found::Plain(p.to_owned()),
        _ => Found::Nothing,
    }
}

/// lyrics.ovh: API pública e sem chave; só letra sem tempos.
fn lyrics_ovh(agent: &ureq::Agent, artist: &str, title: &str) -> Option<String> {
    if artist.trim().is_empty() {
        return None;
    }
    let base = std::env::var("HALO_OVH_API").unwrap_or_else(|_| "https://api.lyrics.ovh/v1".to_owned());
    let enc = |x: &str| crate::art::percent_encode(x);
    let body = read(agent.get(format!("{base}/{}/{}", enc(artist), enc(title))))?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let text = v.get("lyrics")?.as_str()?.replace("\r\n", "\n");
    // Às vezes vem um cabeçalho em francês ("Paroles de la chanson … par …").
    let text = match text.split_once('\n') {
        Some((first, rest)) if first.starts_with("Paroles de la chanson") => rest.to_owned(),
        _ => text,
    };
    (!text.trim().is_empty()).then_some(text)
}

/// Link para procurar a letra no Letras.mus.br pelo navegador (só abre a busca; o Halo não lê o site).
pub fn letras_search_url(track: &Track) -> String {
    let q = format!("site:letras.mus.br {} {}", clean_artist(&track.artist), clean_title(&track.title));
    format!("https://www.google.com/search?q={}", crate::art::percent_encode(&q))
}

/// Letras guardadas no computador: as encontradas online e as que a pessoa sincronizou.
pub mod store {
    use super::{Lyrics, Track};
    use serde::{Deserialize, Serialize};
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    /// Sem letra online: tenta de novo depois disso (alguém pode ter publicado).
    const RETRY_NOTHING: Duration = Duration::from_secs(3 * 24 * 3600);

    #[derive(Serialize, Deserialize)]
    struct File {
        artist: String,
        title: String,
        /// Vazio = não achou letra em lugar nenhum.
        lines: Vec<(f32, String)>,
        synced: bool,
        source: String,
        /// Sincronizada pela própria pessoa: nunca expira nem é substituída por busca online.
        mine: bool,
        saved_at: u64,
    }

    pub enum Saved {
        Lyrics(Lyrics),
        /// Já procurou há pouco e não achou.
        Nothing,
    }

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    /// Nome do arquivo: artista + música normalizados, num hash curto.
    fn path(track: &Track) -> PathBuf {
        let key = format!("{}\u{1}{}", super::clean_artist(&track.artist).to_lowercase(), super::clean_title(&track.title).to_lowercase());
        // FNV-1a 64 bits: estável entre versões e sistemas.
        let mut h: u64 = 0xcbf29ce484222325;
        for b in key.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        crate::logging::data_dir().join("letras").join(format!("{h:016x}.json"))
    }

    pub fn load(track: &Track) -> Option<Saved> {
        let f: File = serde_json::from_slice(&std::fs::read(path(track)).ok()?).ok()?;
        if f.lines.is_empty() {
            let fresh = now().saturating_sub(f.saved_at) < RETRY_NOTHING.as_secs();
            return fresh.then_some(Saved::Nothing);
        }
        let source = if f.mine { "sua sincronização".to_owned() } else { f.source };
        Some(Saved::Lyrics(Lyrics { lines: f.lines, synced: f.synced, source }))
    }

    /// Se a letra guardada foi feita pela pessoa.
    pub fn is_mine(track: &Track) -> bool {
        std::fs::read(path(track)).ok().and_then(|b| serde_json::from_slice::<File>(&b).ok()).is_some_and(|f| f.mine)
    }

    pub fn save(track: &Track, lyrics: &Lyrics, mine: bool) {
        // Nunca troca uma letra feita pela pessoa por uma achada online.
        if !mine && is_mine(track) {
            return;
        }
        write(File {
            artist: track.artist.clone(),
            title: track.title.clone(),
            lines: lyrics.lines.clone(),
            synced: lyrics.synced,
            source: lyrics.source.clone(),
            mine,
            saved_at: now(),
        }, track);
    }

    pub fn save_nothing(track: &Track) {
        if is_mine(track) {
            return;
        }
        write(File { artist: track.artist.clone(), title: track.title.clone(), lines: Vec::new(), synced: false, source: String::new(), mine: false, saved_at: now() }, track);
    }

    /// Apaga o que está guardado para esta música (volta a buscar online).
    pub fn forget(track: &Track) {
        let _ = std::fs::remove_file(path(track));
    }

    fn write(f: File, track: &Track) {
        let p = path(track);
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec(&f) {
            let _ = std::fs::write(p, json);
        }
    }
}

/// Publica uma letra no LRCLIB (https://lrclib.net/docs#publish-a-new-lyrics).
/// Cada publicação precisa de um token de prova de trabalho: pede um desafio e procura um `nonce`
/// cujo SHA-256 de `prefix + nonce` seja menor ou igual ao alvo. Leva de segundos a alguns minutos.
pub fn publish(track: &Track, lines: &[(f32, String)]) -> Result<(), String> {
    let duration = track.duration.filter(|d| *d >= 1.0).ok_or("o player não informou a duração da música")?;
    let agent = crate::http::agent(Duration::from_secs(30));
    let body = agent
        .post(format!("{}/request-challenge", api()))
        .send_empty()
        .map_err(|e| format!("desafio: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let prefix = v["prefix"].as_str().ok_or("desafio sem prefixo")?;
    let target = v["target"].as_str().ok_or("desafio sem alvo")?;
    let nonce = solve_challenge(prefix, target).ok_or("alvo do desafio inválido")?;

    let plain: Vec<&str> = lines.iter().map(|(_, l)| l.as_str()).filter(|l| !l.trim().is_empty()).collect();
    let album = if track.album.trim().is_empty() { &track.title } else { &track.album };
    let payload = serde_json::json!({
        "trackName": track.title,
        "artistName": track.artist,
        "albumName": album,
        "duration": duration.round(),
        "plainLyrics": plain.join("\n"),
        "syncedLyrics": to_lrc(lines),
    });
    let resp = agent
        .post(format!("{}/publish", api()))
        .header("X-Publish-Token", format!("{prefix}:{nonce}"))
        .header("Content-Type", "application/json")
        .config()
        .http_status_as_error(false)
        .build()
        .send(payload.to_string())
        .map_err(|e| format!("publicar: {e}"))?;
    let status = resp.status();
    if status.as_u16() == 201 || status.is_success() {
        Ok(())
    } else {
        let mut resp = resp;
        let msg = resp.body_mut().read_to_string().unwrap_or_default();
        Err(format!("o LRCLIB recusou (HTTP {status}): {}", msg.chars().take(200).collect::<String>()))
    }
}

/// Procura o `nonce` do desafio do LRCLIB (mesmo algoritmo do LRCGET, citado na documentação).
pub fn solve_challenge(prefix: &str, target_hex: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    let target: Vec<u8> = (0..target_hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(target_hex.get(i..i + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    if target.len() != 32 {
        return None;
    }
    let mut nonce: u64 = 0;
    loop {
        let hash = Sha256::digest(format!("{prefix}{nonce}").as_bytes());
        // Comparação byte a byte, do mais significativo: hash <= alvo.
        if hash.as_slice() <= target.as_slice() {
            return Some(nonce.to_string());
        }
        nonce += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc() {
        let lines = parse_lrc("[00:01.50] Olá\n[ar: alguém]\n[00:03.00][00:10.00] Refrão\n[00:05.00]\n");
        assert_eq!(lines, vec![(1.5, "Olá".into()), (3.0, "Refrão".into()), (5.0, String::new()), (10.0, "Refrão".into())]);
        let l = Lyrics { lines, synced: true, source: "teste".into() };
        assert_eq!(l.line_at(0.5), None);
        assert_eq!(l.line_at(3.2), Some(1));
        assert_eq!(l.next_change(3.2), Some(5.0));
    }

    #[test]
    fn cleans_titles() {
        assert_eq!(clean_title("Evidências (Ao Vivo)"), "Evidências");
        assert_eq!(clean_title("Tempo Perdido - Remastered 2011"), "Tempo Perdido");
        assert_eq!(clean_title("Flowers [Official Video]"), "Flowers");
        assert_eq!(clean_title("Cheia de Manias (feat. Fulano)"), "Cheia de Manias");
        assert_eq!(clean_title("Song feat. Someone"), "Song");
        // Parênteses que fazem parte do nome ficam.
        assert_eq!(clean_title("Ainda Bem (Que Você Existe)"), "Ainda Bem (Que Você Existe)");
    }

    #[test]
    fn candidates_from_youtube_titles() {
        let t = Track {
            title: "Legião Urbana - Tempo Perdido (Clipe Oficial)".into(),
            artist: "LegiaoUrbanaVEVO".into(),
            album: String::new(),
            duration: None,
        };
        let c = candidates(&t);
        assert!(c.contains(&("Legião Urbana".into(), "Tempo Perdido".into())), "{c:?}");
    }

    #[test]
    fn lrc_round_trip() {
        let lines = vec![(1.5, "Olá".to_owned()), (65.25, "Refrão".to_owned())];
        let lrc = to_lrc(&lines);
        assert_eq!(lrc, "[00:01.50] Olá\n[01:05.25] Refrão");
        assert_eq!(parse_lrc(&lrc), lines);
    }

    #[test]
    fn challenge_solution_meets_target() {
        use sha2::{Digest, Sha256};
        // Alvo fácil para o teste ser rápido: primeiro byte zero.
        let target = format!("00{}", "F".repeat(62));
        let nonce = solve_challenge("abc", &target).unwrap();
        let hash = Sha256::digest(format!("abc{nonce}").as_bytes());
        assert_eq!(hash[0], 0);
        assert!(solve_challenge("abc", "zz").is_none());
    }

    /// Pede um desafio real ao LRCLIB e resolve (não publica nada). `cargo test -- --ignored desafio_real`
    #[test]
    #[ignore]
    fn desafio_real() {
        let agent = crate::http::agent(Duration::from_secs(30));
        let body = agent.post(format!("{}/request-challenge", api())).send_empty().unwrap().body_mut().read_to_string().unwrap();
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let (prefix, target) = (v["prefix"].as_str().unwrap(), v["target"].as_str().unwrap());
        let start = std::time::Instant::now();
        let nonce = solve_challenge(prefix, target).unwrap();
        println!("alvo {target}: nonce {nonce} em {:.1?}", start.elapsed());
    }

    /// Busca de verdade no LRCLIB (precisa de internet). `cargo test -- --ignored busca_real`
    #[test]
    #[ignore]
    fn busca_real() {
        let t = |artist: &str, title: &str| Track { title: title.into(), artist: artist.into(), album: String::new(), duration: None };
        for (a, m) in [("Legião Urbana", "Tempo Perdido"), ("Catavento", "Se Não Vai"), ("Legiao Urbana", "Tempo Perdido (Ao Vivo)")] {
            let l = fetch_online(&t(a, m));
            println!("{a} - {m}: {:?}", l.as_ref().map(|l| (l.synced, l.source.clone(), l.lines.len())));
            assert!(l.is_some_and(|l| l.synced));
        }
    }

    #[test]
    fn names_ignore_accents() {
        assert!(same_name("Legião Urbana", "legiao urbana"));
        assert!(same_name("Catavento", "CATAVENTO"));
        assert!(!same_name("Catavento", "Legião Urbana"));
    }

    #[test]
    fn approximate_spreads_lines() {
        let l = approximate("um\n\ndois\ntrês", Some(100.0));
        assert_eq!(l.len(), 3);
        assert!((l[0].0 - 8.0).abs() < 0.01);
        assert!(l[1].0 > l[0].0 && l[2].0 > l[1].0 && l[2].0 < 92.0);
    }
}
