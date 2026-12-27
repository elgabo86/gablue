//! Descriptions françaises des jeux : récupérées à l'ouverture de la page
//! depuis Steam (jeux PC, `l=french`) puis Wikipédia FR en repli, et rangées
//! dans le dossier partagé `assets/descriptions.txt` (même clé que
//! `years.txt`, synchronisé par Syncthing comme les visuels).
//!
//! Chemin éprouvé : une description de mauvaise qualité est pire qu'aucune.
//! La description courte de Steam passe d'abord (si elle est en français),
//! sinon la longue coupée après « À propos du jeu » (le début est souvent
//! actualités/wishlist/Discord, parfois en anglais). Chaque texte doit
//! passer l'heuristique de langue française et ne contenir aucun motif
//! promotionnel. Wikipédia exige que le titre corresponde et que la première
//! phrase dise « jeu » (pas une série, pas un homonyme).

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use crate::covers::{
    http_get_text, key_of, load_identities, load_years, parse_json, save_years, urlencode,
    write_atomic, years_path,
};

/// Longueur maximale d'une description (caractères).
const MAX_LEN: usize = 1000;
/// Délai entre deux variantes de titre (Steam/Wikipédia sont gratuits).
const PAUSE: Duration = Duration::from_millis(150);
/// Fichier partagé des descriptions.
pub fn path(assets: &Path) -> PathBuf {
    assets.join("descriptions.txt")
}

/// Lit `descriptions.txt` : `clé=texte`, commentaires `#` ignorés.
pub fn load(path: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        // une vieille entrée promotionnelle (liste d'envies, précommande…)
        // est ignorée : elle sera re-récupérée proprement à l'ouverture et
        // effacée du fichier partagé
        if !key.is_empty() && !value.is_empty() && !junk(value) {
            out.insert(key.to_string(), value.to_string());
        }
    }
    out
}

/// Écrit une description en **fusionnant** avec le fichier du disque
/// (temporaire + renommage atomique) : d'autres postes Syncthing peuvent
/// avoir ajouté des lignes entre-temps.
pub fn store(path: &Path, key: &str, text: &str) {
    let mut all = load(path);
    all.insert(key.to_string(), text.to_string());
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut sortie =
        String::from("# descriptions en français des jeux : clé=texte (une ligne par jeu, partagé Syncthing)\n");
    for (cle, valeur) in &all {
        sortie.push_str(&format!("{cle}={valeur}\n"));
    }
    write_atomic(path, sortie.as_bytes());
}

/// Description trouvée et sa provenance (journal).
pub struct Fetched {
    pub text: String,
    pub source: String,
    /// Année de sortie quand la source en donne une fiable (Steam `release_date`).
    pub year: Option<u32>,
}

/// Cherche la description française d'un jeu. `noms` : nom affiché
/// (SteamGridDB) puis nom du paquet — chacun décline ses variantes de suffixe
/// (Recompiled, Remastered, HD, FR, parenthèses).
pub fn fetch(noms: &[String], annee: Option<u32>) -> Option<Fetched> {
    fetch_mode(noms, annee, true)
}

/// Passe Steam seule (sans Wikipédia) pour ne pas se faire limiter par le
/// wiki pendant un bulk ; les jeux sans fiche Steam FR seront repris plus tard.
pub fn fetch_steam(noms: &[String]) -> Option<Fetched> {
    fetch_mode(noms, None, false)
}

fn fetch_mode(noms: &[String], annee: Option<u32>, wiki: bool) -> Option<Fetched> {
    let mut premier = true;
    for variant in variantes(noms) {
        if !premier {
            std::thread::sleep(PAUSE);
        }
        premier = false;
        if let Some((text, title, year)) = steam_lookup(&variant) {
            return Some(Fetched {
                text,
                source: format!("Steam « {title} »"),
                year,
            });
        }
        if wiki
            && let Some((text, title)) = wiki_lookup(&variant, annee)
        {
            return Some(Fetched {
                text,
                source: format!("Wikipédia « {title} »"),
                year: None,
            });
        }
    }
    None
}

/// Variantes de titre à essayer, du plus précis au plus dépouillé.
pub fn variantes(noms: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut ajoute = |nom: &str| {
        let nom = nom.trim();
        if !nom.is_empty() && !out.iter().any(|x| x == nom) {
            out.push(nom.to_string());
        }
    };
    for nom in noms {
        ajoute(nom);
    }
    let suffixes = [
        "recompiled",
        "recomp",
        "recompilation",
        "remastered",
        "remaster",
        "hd version",
        "hd remastered",
        "hd",
        "fr",
        "enhanced edition",
        "definitive edition",
    ];
    for nom in noms {
        let mut base = nom.trim().to_string();
        loop {
            let trimmed = base.trim_end();
            if trimmed.ends_with(')')
                && let Some(start) = trimmed.rfind('(')
            {
                let sans = trimmed[..start].trim_end();
                if sans.is_empty() {
                    break;
                }
                base = sans.to_string();
                ajoute(&base);
                continue;
            }
            break;
        }
        let mut changed = true;
        while changed {
            changed = false;
            let low = base.to_lowercase();
            for suf in suffixes {
                if low.ends_with(&format!(" {suf}")) {
                    let cut = base.len() - (suf.len() + 1);
                    if base.is_char_boundary(cut) {
                        base = base[..cut]
                            .trim_end_matches(|c| c == ' ' || c == '-' || c == ':' || c == '–' || c == '—')
                            .to_string();
                        if !base.is_empty() {
                            ajoute(&base);
                        }
                        changed = true;
                        break;
                    }
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- nettoyage

fn fold(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ý' | 'ÿ' => 'y',
        _ => c,
    }
}

/// Minuscules sans accents ni ponctuation (comparaison de titres).
pub fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let c = c.to_lowercase().next().unwrap_or(c);
        let c = fold(c);
        if c.is_alphanumeric() {
            out.push(c);
        }
    }
    out
}

fn sans_balises(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut dedans = false;
    for c in text.chars() {
        match c {
            '<' => {
                dedans = true;
                out.push(' ');
            }
            '>' => dedans = false,
            _ if !dedans => out.push(c),
            _ => {}
        }
    }
    out
}

fn html_unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        if let Some(end) = after.find(';')
            && end <= 10
        {
            let ent = &after[1..end];
            let rep: Option<String> = match ent {
                "amp" => Some("&".into()),
                "quot" => Some("\"".into()),
                "apos" => Some("'".into()),
                "lt" => Some("<".into()),
                "gt" => Some(">".into()),
                "nbsp" => Some(" ".into()),
                _ => {
                    let num = ent
                        .strip_prefix("#x")
                        .or_else(|| ent.strip_prefix("#X"))
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .or_else(|| {
                            ent.strip_prefix('#').and_then(|d| d.parse::<u32>().ok())
                        });
                    num.and_then(char::from_u32).map(|c| c.to_string())
                }
            };
            if let Some(rep) = rep {
                out.push_str(&rep);
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

fn symbole(c: char) -> bool {
    let u = c as u32;
    matches!(c, '®' | '™' | '©')
        || (0x1F000..=0x1FAFF).contains(&u)
        || (0x2600..=0x27BF).contains(&u)
        || (0x2B00..=0x2BFF).contains(&u)
        || u == 0xFE0F
        || u == 0x200D
        || u == 0x200B
}

/// Dépouille HTML + entités, retire emojis/symboles et BBCode, aplatit les
/// espaces : la police du launcher n'a pas les glyphes d'emoji.
pub fn clean_text(text: &str) -> String {
    let text = sans_balises(text);
    let text = html_unescape(&text);
    // BBCode : [b], [/b], [list], [*]… (contenu court alphanumérique)
    let mut sans_bb = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '['
            && let Some(fin) = chars[i + 1..].iter().take(10).position(|&c| c == ']')
        {
            let contenu: String = chars[i + 1..i + 1 + fin].iter().collect();
            if !contenu.is_empty()
                && contenu
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '*')
            {
                i += fin + 2;
                continue;
            }
        }
        sans_bb.push(chars[i]);
        i += 1;
    }
    let nettoye: String = sans_bb.chars().filter(|&c| !symbole(c)).collect();
    nettoye.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|mot| !mot.is_empty())
        .map(|mot| mot.to_lowercase())
        .collect()
}

const MOTS_FR: &[&str] = &[
    "le", "la", "les", "un", "une", "des", "du", "de", "et", "ou", "pour", "vous", "votre",
    "vos", "dans", "sur", "avec", "sans", "au", "aux", "ce", "cet", "cette", "ces", "qui",
    "que", "quoi", "dont", "où", "est", "sont", "être", "avoir", "jeu", "jeux", "incarnez",
    "découvrez", "plongez", "explorez", "combattez", "créez", "vivez", "partez", "jouez",
    "grâce", "ainsi", "mais", "plus", "très", "tout", "tous", "toute", "toutes", "leur",
    "leurs", "nous", "nos", "son", "sa", "ses", "par", "entre", "comme", "bien", "aussi",
    "encore", "jamais", "toujours", "c'est", "qu'il", "qu'elle", "parmi", "après", "avant",
];

const MOTS_EN: &[&str] = &[
    "the", "and", "you", "your", "with", "this", "that", "these", "those", "from", "for",
    "are", "is", "was", "were", "be", "been", "have", "has", "will", "can", "play", "over",
    "into", "through", "against", "about", "more", "new", "join", "us", "our", "they",
    "their", "it", "its", "of", "to", "in", "on", "by", "at", "as", "or", "but", "not",
    "all", "who", "what", "when", "where", "how", "why", "world", "puzzle", "puzzles",
];

/// Heuristique : majorité de mots-outils français (pas d'anglais résiduel).
pub fn looks_french(text: &str) -> bool {
    let mots = tokens(text);
    let mut nf = 0usize;
    let mut ne = 0usize;
    for mot in &mots {
        if MOTS_FR.contains(&mot.as_str()) {
            nf += 1;
        }
        if MOTS_EN.contains(&mot.as_str()) {
            ne += 1;
        }
    }
    nf >= 3 && (nf as f32) > (ne as f32) * 1.2
}

fn junk(text: &str) -> bool {
    let low = text.to_lowercase();
    [
        "discord",
        "wishlist",
        "join us",
        "follow us",
        "suivez-nous",
        "abonnez-vous",
        "subscribe",
        "newsletter",
        "introducing",
        "feuille de route",
        "roadmap",
        "bande-annonce",
        "patch notes",
        "à propos du jeu",
        "about the game",
        "inclut le jeu de base",
        "contient le jeu de base",
        "liste d'envies",
        "ajoutez-le",
        "ajoutez à votre",
        "précommande",
        "pré-commande",
        "bientôt disponible",
        "coming soon",
        "disponible été",
        "disponible le",
        "dès maintenant",
        "achetez",
        "buy now",
        "en savoir plus",
        "http://",
        "https://",
    ]
    .iter()
    .any(|motif| low.contains(motif))
        || low.starts_with("nouvelle mise à jour")
}

/// Garde ce qui suit « À propos du jeu » (retire actualités/wishlist/roadmap).
pub fn about_section(text: &str) -> &str {
    let low = text.to_lowercase();
    if let Some(pos) = low.find("à propos du jeu")
        && text.is_char_boundary(pos + "à propos du jeu".len())
    {
        let reste = &text[pos + "à propos du jeu".len()..];
        let reste = reste.trim_start_matches(|c: char| {
            c == ' ' || c == ':' || c == ';' || c == ',' || c == '-' || c == '–' || c == '—'
        });
        return reste;
    }
    text
}

fn tronque_avec_ellipse(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let coupe: String = text.chars().take(max.saturating_sub(1)).collect();
    let coupe = coupe.trim_end();
    format!("{coupe}…")
}

/// 1 à 8 phrases, plafonnées à [`MAX_LEN`] caractères (la carte défile).
pub fn condense(text: &str) -> String {
    let text = clean_text(text);
    if text.is_empty() {
        return text;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut phrases: Vec<String> = Vec::new();
    let mut debut = 0usize;
    for i in 0..chars.len() {
        if matches!(chars[i], '.' | '!' | '?') {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let fin = j >= chars.len()
                || chars[j].is_uppercase()
                || matches!(chars[j], '«' | '"' | '“' | '(');
            if fin {
                let phrase: String = chars[debut..=i].iter().collect();
                let phrase = phrase.trim().to_string();
                if !phrase.is_empty() {
                    phrases.push(phrase);
                }
                debut = j;
            }
        }
    }
    if debut < chars.len() {
        let reste: String = chars[debut..].iter().collect();
        let reste = reste.trim().to_string();
        if !reste.is_empty() {
            phrases.push(reste);
        }
    }
    let mut garde = String::new();
    for phrase in phrases.into_iter().take(8) {
        if garde.is_empty() {
            if phrase.chars().count() > MAX_LEN {
                return tronque_avec_ellipse(&phrase, MAX_LEN);
            }
            garde = phrase;
        } else {
            let cand = format!("{garde} {phrase}");
            if cand.chars().count() > MAX_LEN {
                break;
            }
            garde = cand;
        }
    }
    if garde.is_empty() {
        tronque_avec_ellipse(&text, MAX_LEN)
    } else {
        garde
    }
}

// ---------------------------------------------------------------- HTTP

/// Prochaine requête autorisée, par hôte : Steam et Wikipédia ont des limites
/// séparées. Wikipédia est le point sensible (429 dès qu'on va trop vite) ;
/// Steam encaisse un rythme plus élevé.
struct Hote {
    porte: std::sync::OnceLock<Mutex<Option<std::time::Instant>>>,
    minimum: Duration,
}

static STEAM: Hote = Hote {
    porte: std::sync::OnceLock::new(),
    minimum: Duration::from_millis(300),
};
static WIKIPEDIA: Hote = Hote {
    porte: std::sync::OnceLock::new(),
    minimum: Duration::from_millis(1500),
};
/// Disjoncteur Wikipédia : au premier 429 d'un run, on n'insiste plus sur le
/// wiki (les workers finissent la passe Steam et un prochain run reprendra).
static WIKIPEDIA_KO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn hote(url: &str) -> &'static Hote {
    if url.contains("wikipedia.org") {
        &WIKIPEDIA
    } else {
        &STEAM
    }
}

fn pause_requete(url: &str) {
    let hote = hote(url);
    let m = hote.porte.get_or_init(|| Mutex::new(None));
    if let Ok(mut prochaine) = m.lock() {
        let maintenant = std::time::Instant::now();
        if let Some(at) = *prochaine
            && at > maintenant
        {
            std::thread::sleep(at - maintenant);
        }
        *prochaine = Some(std::time::Instant::now() + hote.minimum);
    }
}

fn ralentir_hote(url: &str, attente: Duration) {
    let hote = hote(url);
    let m = hote.porte.get_or_init(|| Mutex::new(None));
    if let Ok(mut prochaine) = m.lock() {
        let jusqu = std::time::Instant::now() + attente;
        if prochaine.is_none_or(|at| at < jusqu) {
            *prochaine = Some(jusqu);
        }
    }
}

/// Requête JSON avec retry et backoff exponentiel (429/5xx/réseau/parse) :
/// un échec transitoire ne doit pas graver « introuvable ». Un 429 met aussi
/// l'hôte en pause pour tous les workers (pas de tempête de retries).
fn get_json(url: &str) -> Option<Value> {
    let wiki = url.contains("wikipedia.org");
    if wiki && WIKIPEDIA_KO.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let mut attente = Duration::from_millis(500);
    for essai in 0..5 {
        pause_requete(url);
        match http_get_text(url, &[]) {
            Ok(body) if !body.trim().is_empty() => {
                if let Ok(json) = parse_json(&body) {
                    return Some(json);
                }
            }
            Ok(_) => {}
            Err(err) => {
                let bas = err.to_lowercase();
                if bas.contains("429") || bas.contains("too many") {
                    if wiki {
                        WIKIPEDIA_KO.store(true, std::sync::atomic::Ordering::Relaxed);
                        ralentir_hote(url, Duration::from_secs(60));
                        return None;
                    }
                    let pause = Duration::from_secs(5 * (essai as u64 + 1));
                    ralentir_hote(url, pause);
                }
            }
        }
        if essai < 4 {
            ralentir_hote(url, attente);
            std::thread::sleep(attente);
            attente = (attente * 2).min(Duration::from_secs(8));
        }
    }
    None
}

// ---------------------------------------------------------------- Steam

fn steam_appdetails(appid: u64, lang: &str) -> Option<Value> {
    let url = format!("https://store.steampowered.com/api/appdetails?appids={appid}&l={lang}");
    let json = get_json(&url)?;
    let entree = json.get(appid.to_string())?;
    if !entree.get("success").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    entree.get("data").cloned()
}

/// Année de sortie lue dans `release_date.date` de Steam (« 19 Apr, 2011 »).
fn annee_steam(detail: &Value) -> Option<u32> {
    let date = detail
        .get("release_date")
        .and_then(|d| d.get("date"))
        .and_then(Value::as_str)?;
    date.split(|c: char| !c.is_ascii_digit())
        .filter(|mot| mot.len() == 4)
        .filter_map(|mot| mot.parse::<u32>().ok())
        .find(|annee| (1950..=2100).contains(annee))
}

/// Suffixe normalisé d'une édition/version du même jeu (« Game of the Year
/// Edition », « Deluxe »…) : accepté seulement pour ces formes connues, jamais
/// pour un titre différent qui commencerait pareil (« Reigns Beyond »).
fn suffixe_edition(reste: &str) -> bool {
    reste.ends_with("edition")
        || matches!(
        reste,
        "gameoftheyear"
            | "goty"
            | "gotyedition"
            | "deluxeedition"
            | "digitaldeluxeedition"
            | "definitiveedition"
            | "remastered"
            | "remaster"
            | "remasteredversion"
            | "hdremaster"
            | "hdremastered"
            | "hd"
            | "enhancededition"
            | "specialedition"
            | "completeedition"
            | "ultimateedition"
            | "collectorsedition"
            | "collectoredition"
            | "standardedition"
            | "goldedition"
            | "premiumedition"
            | "anniversaryedition"
            | "directorscut"
    )
}

fn steam_search(terme: &str, langue: &str) -> Vec<Value> {
    // cc explicite obligatoire : sans pays, storesearch rend 0 résultat selon
    // la géolocalisation (constaté 26/12/2026 depuis la Suisse)
    let url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l={langue}&cc=CH",
        urlencode(terme)
    );
    get_json(&url)
        .and_then(|found| found.get("items").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

/// Candidats Steam appariés au titre normalisé : exact d'abord, puis une
/// édition/version du même titre (GOTY, Deluxe…).
fn steam_candidats(norm: &str, items: &[Value]) -> Vec<(u64, String)> {
    let mut exacts = Vec::new();
    let mut editions = Vec::new();
    for item in items {
        let nom = item.get("name").and_then(Value::as_str).unwrap_or("");
        let n = normalise(nom);
        let Some(appid) = item.get("id").and_then(Value::as_u64) else {
            continue;
        };
        if n == norm {
            exacts.push((appid, nom.to_string()));
        } else if let Some(reste) = n.strip_prefix(norm)
            && suffixe_edition(reste)
        {
            editions.push((appid, nom.to_string()));
        }
    }
    exacts.extend(editions);
    exacts
}

fn steam_lookup(terme: &str) -> Option<(String, String, Option<u32>)> {
    let norm = normalise(terme);
    if norm.is_empty() {
        return None;
    }
    // Recherche en anglais d'abord : les titres SteamGridDB sont anglais, et
    // storesearch en français renvoie le nom localisé (« LEGO® Batman™ :
    // L'Héritage du Chevalier Noir ») qui ne correspond plus au titre cherché.
    // Repli sur la recherche française si rien ne correspond.
    let mut candidats = steam_candidats(&norm, &steam_search(terme, "english"));
    if candidats.is_empty() {
        candidats = steam_candidats(&norm, &steam_search(terme, "french"));
    }
    for (appid, nom) in candidats {
        let nom = nom.as_str();
        let Some(detail) = steam_appdetails(appid, "french") else {
            continue;
        };
        let type_app = detail.get("type").and_then(Value::as_str);
        if !matches!(type_app, None | Some("game")) {
            continue;
        }
        let court = clean_text(detail.get("short_description").and_then(Value::as_str).unwrap_or(""));
        let long = clean_text(detail.get("detailed_description").and_then(Value::as_str).unwrap_or(""));
        let long = about_section(&long).to_string();
        // la longue passe d'abord (plus détaillée), la courte en repli
        let candidats = [("detailed_description", long), ("short_description", court)];
        let mut anglais: Option<Value> = None;
        for (champ, texte) in candidats {
            if texte.is_empty() || junk(&texte) || !looks_french(&texte) {
                continue;
            }
            // Steam renvoie l'anglais quand la fiche n'est pas traduite
            if anglais.is_none() {
                anglais = steam_appdetails(appid, "english");
            }
            let en = anglais
                .as_ref()
                .and_then(|d| d.get(champ))
                .and_then(Value::as_str)
                .map(clean_text)
                .map(|t| {
                    if champ == "detailed_description" {
                        about_section(&t).to_string()
                    } else {
                        t
                    }
                })
                .unwrap_or_default();
            if !en.is_empty() && normalise(&en) == normalise(&texte) {
                continue;
            }
            let text = condense(&texte);
            if !text.is_empty() {
                return Some((text, nom.to_string(), annee_steam(&detail)));
            }
        }
    }
    None
}

// ---------------------------------------------------------------- Wikipédia FR

fn premiere_phrase(extrait: &str) -> &str {
    let chars: Vec<(usize, char)> = extrait.char_indices().collect();
    for (idx, &(pos, c)) in chars.iter().enumerate() {
        if matches!(c, '.' | '!' | '?') {
            let suivant = chars.get(idx + 1).map(|&(_, c)| c);
            if suivant.is_none_or(|c| c.is_whitespace()) {
                return &extrait[..pos + c.len_utf8()];
            }
        }
    }
    let max = extrait
        .char_indices()
        .nth(250)
        .map(|(pos, _)| pos)
        .unwrap_or(extrait.len());
    &extrait[..max]
}

fn sans_phonetique(extrait: &str) -> String {
    let chars: Vec<char> = extrait.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '(' {
            // cherche la parenthèse fermante et une écriture non latine
            if let Some(fin) = chars[i + 1..].iter().position(|&c| c == ')') {
                let contenu: String = chars[i + 1..i + 1 + fin].iter().collect();
                let non_latin = contenu.chars().any(|c| {
                    let u = c as u32;
                    (0x3000..=0x9FFF).contains(&u)
                        || (0xAC00..=0xD7AF).contains(&u)
                        || (0x0400..=0x04FF).contains(&u)
                });
                if non_latin || contenu.chars().count() > 60 {
                    i += fin + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn wiki_lookup(terme: &str, annee: Option<u32>) -> Option<(String, String)> {
    let norm = normalise(terme);
    if norm.is_empty() {
        return None;
    }
    let url = format!(
        "https://fr.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit=6&format=json",
        urlencode(terme)
    );
    let found = get_json(&url)?;
    let hits = found
        .get("query")
        .and_then(|q| q.get("search"))
        .and_then(Value::as_array)?;
    let mut scores: Vec<(i32, usize, String)> = Vec::new();
    for (pos, hit) in hits.iter().enumerate() {
        let title = hit.get("title").and_then(Value::as_str).unwrap_or("");
        if title.is_empty() {
            continue;
        }
        let tnorm = normalise(title);
        let base = if title.ends_with(')')
            && let Some(start) = title.rfind(" (")
        {
            title[..start].trim()
        } else {
            title
        };
        let bnorm = normalise(base);
        let mut score = 0i32;
        if tnorm == norm {
            score = 3;
        } else if bnorm == norm {
            score = 2;
        } else if let Some(reste) = norm.strip_prefix(&bnorm)
            && reste.len() == 4
            && reste.chars().all(|c| c.is_ascii_digit())
            && (reste.starts_with("19") || reste.starts_with("20"))
        {
            score = 2;
        }
        if score == 0 {
            continue;
        }
        if title.to_lowercase().contains("jeu vidéo") {
            score += 2;
        }
        if let Some(a) = annee
            && title.contains(&a.to_string())
        {
            score += 1;
        }
        scores.push((score, pos, title.to_string()));
    }
    scores.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, _, title) in scores.into_iter().take(3) {
        let page = urlencode(&title.replace(' ', "_"));
        let url = format!("https://fr.wikipedia.org/api/rest_v1/page/summary/{page}");
        let Some(summary) = get_json(&url) else {
            continue;
        };
        if summary.get("type").and_then(Value::as_str) != Some("standard") {
            continue;
        }
        let desc = summary.get("description").and_then(Value::as_str).unwrap_or("");
        let extract = summary.get("extract").and_then(Value::as_str).unwrap_or("");
        // première phrase seulement : « Pico-8 est une console… » qui parle de
        // jeux plus loin n'est PAS un jeu
        let phrase1 = premiere_phrase(extract);
        let tete = format!("{desc} {phrase1}");
        if !tokens(&tete).iter().any(|m| m == "jeu" || m == "jeux") {
            continue;
        }
        // page de série/franchise/liste : ce n'est pas le jeu
        let low = phrase1.to_lowercase();
        if [
            "série de jeux",
            "franchise de jeux",
            "saga de jeux",
            "liste de jeux",
            "est une série",
            "est un série",
            "est une franchise",
            "est une saga",
        ]
        .iter()
        .any(|m| low.contains(m))
        {
            continue;
        }
        let extrait = sans_phonetique(extract);
        let text = condense(&extrait);
        if !text.is_empty() {
            return Some((text, title));
        }
    }
    None
}

/// Bilan d'un `--descriptions`.
#[derive(Debug, Default)]
pub struct UpdateReport {
    pub scraped: usize,
    pub skipped: usize,
    pub missing: usize,
}

/// Téléchargements de front pour `--descriptions` (Steam/Wikipédia gratuits) :
/// le pacing par hôte (voir [`STEAM`] / [`WIKIPEDIA`]) reste la vraie limite.
const UPDATE_WORKERS: usize = 4;

struct Job {
    key: String,
    noms: Vec<String>,
    annee: Option<u32>,
}

/// Récupère et range la description d'**un** jeu si elle manque (identité,
/// année et fichier partagé relus du disque : utilisable depuis la CLI ou un
/// fil de fond sans état de l'interface). Renvoie `None` si elle est déjà là
/// ou introuvable.
pub fn ensure_game(assets: &Path, slug: &str, pack_name: &str) -> Option<(String, Fetched)> {
    let path = self::path(assets);
    let identities = load_identities(&crate::covers::identities_path(assets));
    let key = key_of(&identities, slug);
    if load(&path).contains_key(&key) {
        return None;
    }
    let mut noms = Vec::new();
    if let Some(identity) = identities.get(slug)
        && !identity.name.trim().is_empty()
    {
        noms.push(identity.name.trim().to_string());
    }
    let pack = pack_name.trim();
    if !pack.is_empty() && !noms.iter().any(|nom| nom == pack) {
        noms.push(pack.to_string());
    }
    if noms.is_empty() {
        return None;
    }
    let years_file = years_path(assets);
    let mut years = load_years(&years_file);
    let annee = years.get(&key).copied().flatten();
    let trouve = fetch(&noms, annee)?;
    store(&path, &key, &trouve.text);
    if let Some(year) = trouve.year
        && years.get(&key).and_then(|y| *y).is_none()
    {
        years.insert(key.clone(), Some(year));
        save_years(&years_file, &years);
    }
    Some((key, trouve))
}

/// Récupère les descriptions manquantes de tous les jeux listés (`slug`,
/// nom du paquet), dans le fichier partagé `assets/descriptions.txt`.
/// Même politique que l'interface : une description déjà là n'est jamais
/// redemandée ; quatre workers au plus interrogent Steam/Wikipédia (ou Steam
/// seul si `steam_only`), le fil principal écrit le fichier en fusion.
pub fn update_all<F>(
    assets: &Path,
    games: &[(String, String)],
    steam_only: bool,
    report: &mut F,
) -> UpdateReport
where
    F: FnMut(String),
{
    let path = self::path(assets);
    let mut existing = load(&path);
    let identities = load_identities(&crate::covers::identities_path(assets));
    let years_file = years_path(assets);
    let mut years = load_years(&years_file);
    let mut jobs: VecDeque<Job> = VecDeque::new();
    let mut seen = std::collections::HashSet::new();
    let mut totals = UpdateReport::default();

    for (slug, nom_paquet) in games {
        let key = key_of(&identities, slug);
        if existing.contains_key(&key) || !seen.insert(key.clone()) {
            totals.skipped += 1;
            continue;
        }
        let mut noms = Vec::new();
        if let Some(identity) = identities.get(slug)
            && !identity.name.trim().is_empty()
        {
            noms.push(identity.name.trim().to_string());
        }
        let nom_paquet = nom_paquet.trim();
        if !nom_paquet.is_empty() && !noms.iter().any(|nom| nom == nom_paquet) {
            noms.push(nom_paquet.to_string());
        }
        if noms.is_empty() {
            totals.missing += 1;
            continue;
        }
        let annee = years.get(&key).copied().flatten();
        jobs.push_back(Job { key, noms, annee });
    }

    if !jobs.is_empty() {
        let queue = Mutex::new(jobs);
        let (tx, rx) = std::sync::mpsc::channel::<(Job, Option<Fetched>)>();
        let workers = UPDATE_WORKERS.min(games.len()).max(1);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let tx = tx.clone();
                let queue = &queue;
                scope.spawn(move || {
                    loop {
                        let job = match queue.lock() {
                            Ok(mut queue) => queue.pop_front(),
                            Err(_) => None,
                        };
                        let Some(job) = job else {
                            break;
                        };
                        let found = if steam_only {
                            fetch_steam(&job.noms)
                        } else {
                            fetch(&job.noms, job.annee)
                        };
                        std::thread::sleep(PAUSE);
                        if tx.send((job, found)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(tx);
            for (job, found) in rx {
                match found {
                    Some(trouve) => {
                        store(&path, &job.key, &trouve.text);
                        existing.insert(job.key.clone(), trouve.text);
                        if let Some(year) = trouve.year
                            && years.get(&job.key).and_then(|y| *y).is_none()
                        {
                            years.insert(job.key.clone(), Some(year));
                            save_years(&years_file, &years);
                        }
                        totals.scraped += 1;
                        report(format!("description « {} » via {}", job.key, trouve.source));
                    }
                    None => {
                        totals.missing += 1;
                        report(format!("description « {} » introuvable", job.key));
                    }
                }
            }
        });
    }
    totals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_et_ecrit_en_fusion() {
        let dir = std::env::temp_dir().join(format!("glauncher-desc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = path(&dir);
        std::fs::write(
            &p,
            "# commentaire\nportail=Un jeu avec = dans le texte\npub=Ajoutez-le à votre liste d'envies dès maintenant !\n",
        )
        .unwrap();
        let map = load(&p);
        assert_eq!(map.get("portail").map(String::as_str), Some("Un jeu avec = dans le texte"));
        assert!(!map.contains_key("pub"), "entrée promotionnelle ignorée");
        store(&p, "zelda", "Une aventure en français.");
        let map = load(&p);
        assert_eq!(map.get("portail").map(String::as_str), Some("Un jeu avec = dans le texte"));
        assert_eq!(map.get("zelda").map(String::as_str), Some("Une aventure en français."));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_game_ne_redemande_pas_une_description_presente() {
        let dir = std::env::temp_dir().join(format!("glauncher-desc-ensure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        store(&path(&dir), "zelda", "Une aventure déjà là.");
        // déjà présente : aucune requête réseau
        assert!(ensure_game(&dir, "zelda", "Zelda.lgp").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn variantes_retirent_suffixes_et_parentheses() {
        let v = variantes(&[
            "Banjo-Kazooie Recompiled".to_string(),
            "Zelda (HD Version)".to_string(),
        ]);
        assert!(v.contains(&"Banjo-Kazooie".to_string()));
        assert!(v.contains(&"Banjo-Kazooie Recompiled".to_string()));
        assert!(v.contains(&"Zelda".to_string()));
    }

    #[test]
    fn nettoyage_html_entites_emoji() {
        let t = clean_text("<p>Portail&nbsp;2&nbsp;: &quot;jeu&quot; 🕸️ <b>culte</b></p>");
        assert_eq!(t, "Portail 2 : \"jeu\" culte");
    }

    #[test]
    fn langue_et_motifs_promotionnels() {
        assert!(looks_french(
            "Baba Is You est un jeu de réflexion dont les règles se présentent sous forme de blocs."
        ));
        assert!(!looks_french(
            "Play over 200 official puzzles and over 1,000 user created puzzles in the Workshop."
        ));
        assert!(!looks_french("The spiritual successor from its original designer."));
        assert!(junk("Join us on Discord!"));
        assert!(junk("Wishlist Now!"));
        assert!(junk(
            "Disponible été 2027 - Ajoutez-le à votre liste d'envies dès maintenant !"
        ));
        assert!(junk("Précommandez dès maintenant"));
        assert!(!junk("Un jeu de plateformes en français."));
    }

    #[test]
    fn about_section_retire_l_actualite() {
        let t = clean_text("INTRODUCING: MINIGOLF BLAST JOIN THE DISCORD COMMUNITY À propos du jeu Un jeu de puzzles.");
        assert_eq!(about_section(&t), "Un jeu de puzzles.");
    }

    #[test]
    fn condense_borne_les_phrases() {
        let t = condense("Première phrase. Deuxième phrase. Troisième phrase. Quatrième phrase.");
        assert!(t.contains("Quatrième"));
        assert!(t.chars().count() <= MAX_LEN);
        let long = format!("{}fin", "a ".repeat(600));
        assert!(condense(&long).chars().count() <= MAX_LEN);
    }
}
