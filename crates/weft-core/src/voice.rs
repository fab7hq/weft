//! Voice: what reads the person's speech, and the languages it knows. The
//! packs are TinyASR's, each for one language or a few related ones, at one
//! fixed version. What a client shows of all this is the [`View`].

use serde::{Deserialize, Serialize};

/// What reads speech.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// The computer that runs Weft, with the packs added there.
    #[default]
    Computer,
    /// The service at the address the person set.
    Service,
}

/// The service's settings: `[voice]` in `config.toml`. Its key is never here.
#[derive(Debug, Clone, PartialEq)]
pub struct Set {
    pub by: By,
    pub address: String,
    pub model: String,
}

pub const ADDRESS: &str = "https://api.openai.com/v1";
pub const MODEL: &str = "gpt-transcribe";

impl Default for Set {
    fn default() -> Self {
        Set { by: By::Computer, address: ADDRESS.into(), model: MODEL.into() }
    }
}

/// An address speech may be sent to, with no `/` after it. Over plain HTTP
/// only on the person's own network: the voice and the key go with it.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim().trim_end_matches('/');
    let rest = match typed.split_once("://")? {
        ("https", rest) => rest,
        ("http", rest) if own_network(host_of(rest)) => rest,
        _ => return None,
    };
    let clean = !typed.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"');
    (clean && !host_of(rest).is_empty() && !rest.contains('@')).then(|| typed.to_string())
}

/// This computer, or one of a private network's addresses.
fn own_network(host: &str) -> bool {
    let parts: Vec<Option<u8>> = host.split('.').map(|p| p.parse().ok()).collect();
    match parts[..] {
        [Some(127 | 10), Some(_), Some(_), Some(_)] => true,
        [Some(192), Some(168), Some(_), Some(_)] => true,
        [Some(172), Some(16..=31), Some(_), Some(_)] => true,
        _ => matches!(host, "localhost" | "[::1]") || host.ends_with(".local"),
    }
}

fn host_of(rest: &str) -> &str {
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    }
}

/// The computer an address names, as the page says where the voice goes.
pub fn host(address: &str) -> &str {
    host_of(address.split_once("://").map_or(address, |(_, rest)| rest))
}

/// A file of TinyASR's: gzipped, with its size and SHA-256 as it comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct File {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// A pack: one language or a few related ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pack {
    /// Its languages' codes, joined with `-`.
    pub id: &'static str,
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl Pack {
    /// Its languages, as the detector is asked for them.
    pub fn codes(&self) -> impl Iterator<Item = &'static str> {
        self.id.split('-')
    }
}

/// Where the files are: one commit of theirs, so they never change.
pub const FROM: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models";

/// What tells speech from silence, needed by every pack.
pub const SPEECH: File = File {
    name: "silero_vad.onnx",
    size: 1_936_861,
    sha256: "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
};

/// What tells one language from another.
pub const LANGUAGE: File = File {
    name: "tinylid.bin",
    size: 3_877_996,
    sha256: "40237963d6012b31ac8a62a3efe887f0a1a1a07ed6dd99bf0b3e48b739029876",
};

const fn pack(id: &'static str, name: &'static str, size: u64, sha256: &'static str) -> Pack {
    Pack { id, name, size, sha256 }
}

/// Every pack, by name.
#[rustfmt::skip]
pub const PACKS: &[Pack] = &[
    pack("am", "Amharic", 36_730_123, "51a75b6df8bdc1b1d220015c5a9849499dfe63b8e1c59b7e9d4fa5777f6bb827"),
    pack("ar", "Arabic", 31_288_180, "ab77dcb6a17fd2b4b0d0ecf1534f6b1147ab28dbabcd6e5a4c4340bdd5eeb4e3"),
    pack("be", "Belarusian", 36_771_925, "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744"),
    pack("bn", "Bengali", 35_834_382, "acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791"),
    pack("bg-sr-hr-bs-sl-mk", "Bulgarian, Serbian, Croatian, Bosnian, Slovenian, Macedonian", 36_792_910, "5a0818f88129b4ca15a6e5684901329a056661d9b8b8025d69ac8bb242d9d189"),
    pack("my", "Burmese", 35_838_550, "d0deec7b8c745e5f66424c3b98e745d300b0c5f881372a040216dfcbdffda7ce"),
    pack("yue", "Cantonese", 39_728_127, "8e7cce5aed5c546930259bb7f0eb5073b72194c2a403775b5b30e00c32fec29e"),
    pack("zh", "Chinese", 37_248_428, "533cd1ccf30fc6f4e0308dfa81f80f0323bacc51a927c1850a24e7a8e176bb59"),
    pack("nl-sv-no-da-is-af", "Dutch, Swedish, Norwegian, Danish, Icelandic, Afrikaans", 38_278_216, "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234"),
    pack("en-km", "English, Khmer", 30_127_841, "3c967ecf85208ef859f8610084df306b844f01a82f072aeda1413f960774d590"),
    pack("en-fa", "English, Persian", 30_111_631, "026ec5da9f9eede7619f2c18e1fe2766a389dd6368f998572d2edc7cb9e36411"),
    pack("en-ru-uk", "English, Russian, Ukrainian", 33_400_935, "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53"),
    pack("en-es-it-pt", "English, Spanish, Italian, Portuguese", 32_201_841, "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20"),
    pack("fr-de", "French, German", 32_274_593, "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226"),
    pack("ka-hy", "Georgian, Armenian", 36_813_389, "28977ea8f4dae34968e1bc8f717dc8c34773fdbad97e5991c4fa369e22e5d73b"),
    pack("el", "Greek", 35_845_004, "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361"),
    pack("gu-bn-pa-si-or-as", "Gujarati, Bengali, Punjabi, Sinhala, Odia, Assamese", 38_290_793, "5199fb8981ed019731d7baa1b078043607814b9c10ee76f0ef741a4583d9c83d"),
    pack("he", "Hebrew", 37_799_563, "dcda824d137c690816796803af6dfccaab82beb3a1d9387e446803b12aa2d365"),
    pack("hi-mr-ur", "Hindi, Marathi, Urdu", 31_845_582, "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed"),
    pack("hu-fi-et", "Hungarian, Finnish, Estonian", 37_774_766, "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353"),
    pack("id-ms", "Indonesian, Malay", 31_307_736, "5f4dc3a9a59b4ffbac3dfcef3cbd487c1859cb3967f38c1400e7a85230ae7eac"),
    pack("ja", "Japanese", 38_764_152, "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7"),
    pack("kk-ky", "Kazakh, Kyrgyz", 37_766_858, "9af0bc3bb49824d7c5e02a9f81118b19d5d8984af75479a8ab18e8e0ccc7bd12"),
    pack("ko", "Korean", 37_771_646, "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0"),
    pack("ku", "Kurdish", 36_787_158, "142e1985f19571e75761fecd7d40d27d67f6c21090e4245cdebbb28205b08ae8"),
    pack("lt-lv", "Lithuanian, Latvian", 36_807_639, "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991"),
    pack("mn", "Mongolian", 36_715_471, "4ad0c074a4996f2e7de27a96504b5967fb53dc218b1c701c7c7b34d87f50f295"),
    pack("fa", "Persian", 35_815_690, "88dce8f9af55e337f325834222808017fe5764a35e5a8ac52375b4779808e71f"),
    pack("pl-cs-sk", "Polish, Czech, Slovak", 31_813_763, "66ecf9a7b787e9dc77e8b1eb56357e38f309101ea8c531825b34961f8da891fd"),
    pack("ro-sq", "Romanian, Albanian", 36_809_390, "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91"),
    pack("tg", "Tajik", 36_742_394, "362f72d70df36b7c7dfeb78b440165d2c3035468dcb39eed0997aa371ebe2f69"),
    pack("ta-te-kn-ml", "Tamil, Telugu, Kannada, Malayalam", 38_749_394, "650a602c38c3472f0edc7aed79419fa059dc1b8887dc2e49e2333503add04853"),
    pack("tt-ba", "Tatar, Bashkir", 37_754_681, "3417ec872ce7cd9fff0935534a01d788d05b66d5c3e1b6c84f2b46d020442052"),
    pack("th-lo", "Thai, Lao", 36_804_870, "0293cfe94a3a344c308365e348570427d6436f7bcc737da961d69eedc4c2b7d8"),
    pack("tr-az", "Turkish, Azerbaijani", 31_313_496, "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78"),
    pack("tk", "Turkmen", 36_778_359, "17c8a03f92f6a80f3d20536fea81b685b8fe801f7b2226c767cf0f27fb27c967"),
    pack("uz", "Uzbek", 34_192_838, "28593eb4d94907077162a508c3953913e25ee1ae7e1c49888812e86e4a955546"),
    pack("vi", "Vietnamese", 36_794_068, "57435cb0ccc03aabd571b15fe550dcb5474f7abc75d4e7f541aaa7d5cf6d25fe"),
];

/// How one pack stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Not added.
    #[default]
    None,
    /// It is being downloaded.
    Coming,
    Here,
    /// Its download did not finish.
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub state: State,
    /// How much of it came, while it does.
    #[serde(default)]
    pub got: u64,
}

/// The service as a client sees it: never its key, only whether there is one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Service {
    pub address: String,
    pub host: String,
    pub model: String,
    pub key: bool,
    /// The last test: `testing`, `works`, or a [`Fault`]'s code.
    #[serde(default)]
    pub test: Option<String>,
}

/// Settings › Voice, and whether the message field has a microphone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub by: By,
    /// The person can speak: a language or a service is set up.
    pub ready: bool,
    pub packs: Vec<Row>,
    pub service: Service,
}

impl View {
    /// The packs the person added, those on their way with them.
    pub fn added(&self) -> impl Iterator<Item = &Row> {
        self.packs.iter().filter(|p| p.state != State::None)
    }

    /// The packs still to add that match what was typed: a language that
    /// begins with it first, then one that holds it.
    pub fn find(&self, typed: &str) -> Vec<&Row> {
        let typed = typed.trim().to_lowercase();
        let rank = |p: &Row| {
            let name = p.name.to_lowercase();
            if name.split(", ").any(|l| l.starts_with(&typed)) {
                Some(0)
            } else {
                name.contains(&typed).then_some(1)
            }
        };
        let left = self.packs.iter().filter(|p| p.state == State::None);
        let mut found: Vec<(usize, &Row)> = left.filter_map(|p| Some((rank(p)?, p))).collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, p)| p).collect()
    }
}

/// A size in whole megabytes, as the page writes it.
pub fn megabytes(bytes: u64) -> u64 {
    (bytes + (1 << 19)) >> 20
}

/// What was heard so far: the words that stay, and those that may change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Heard {
    pub text: String,
    pub open: String,
}

impl Heard {
    /// All of it, as it stands.
    pub fn all(&self) -> String {
        [self.text.trim(), self.open.trim()]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Where words go in a draft: a space before them unless one is there, and
/// one after when a word follows. The draft, and where the words stand in it.
pub fn placed(before: &str, words: &str, after: &str) -> (String, std::ops::Range<usize>) {
    if words.is_empty() {
        return (format!("{before}{after}"), before.len()..before.len());
    }
    let gap = |on: bool| if on { " " } else { "" };
    let ahead = gap(!before.is_empty() && !before.ends_with(char::is_whitespace));
    let behind = gap(after.starts_with(char::is_alphanumeric));
    let at = before.len() + ahead.len();
    (format!("{before}{ahead}{words}{behind}{after}"), at..at + words.len())
}

/// Why speech was not read, or a service's test did not pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Nothing is set up to read it.
    NotReady,
    /// The service does not take the key.
    Key,
    /// There is no such address, or no such model at it.
    NotFound,
    /// The account's limit, or its credit.
    Limit,
    NotReached,
    Failed,
}

impl Fault {
    pub fn code(self) -> &'static str {
        match self {
            Fault::NotReady => "not_ready",
            Fault::Key => "key",
            Fault::NotFound => "not_found",
            Fault::Limit => "limit",
            Fault::NotReached => "not_reached",
            Fault::Failed => "failed",
        }
    }

    /// What an HTTP answer other than a success comes to.
    pub fn of_status(status: u16) -> Self {
        match status {
            0 => Fault::NotReached,
            401 | 403 => Fault::Key,
            404 => Fault::NotFound,
            402 | 429 => Fault::Limit,
            _ => Fault::Failed,
        }
    }
}

/// The few words of a fault, by its code.
pub fn fault_word(code: &str) -> &'static str {
    use crate::words::word;
    match code {
        "not_ready" => word("voice.fault.not_ready"),
        "key" => word("voice.fault.key"),
        "not_found" => word("voice.fault.not_found"),
        "limit" => word("voice.fault.limit"),
        "not_reached" => word("voice.fault.not_reached"),
        _ => word("voice.fault.failed"),
    }
}

/// The most speech one recording holds: at the end of it, listening stops by
/// itself and the words are read.
pub const LONGEST_SECS: usize = 10 * 60;

/// Names to listen for in a project's files: each file's own name, the
/// newest first as they are given, none twice and none that says nothing.
pub fn names<'a>(files: impl IntoIterator<Item = &'a str>, most: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let name = |path: &'a str| path.rsplit('/').next().unwrap_or(path);
    let said = |name: &&str| !name.starts_with('.') && (4..=40).contains(&name.len());
    let new = |name: &&str| seen.insert(name.to_lowercase());
    files.into_iter().map(name).filter(said).filter(new).take(most).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(here: &[&str]) -> View {
        let row = |p: &Pack| Row {
            id: p.id.into(),
            name: p.name.into(),
            size: p.size,
            state: if here.contains(&p.id) { State::Here } else { State::None },
            got: 0,
        };
        View { packs: PACKS.iter().map(row).collect(), ..View::default() }
    }

    #[test]
    fn a_pack_has_a_name_for_each_language_and_a_whole_checksum() {
        for p in PACKS {
            assert_eq!(p.codes().count(), p.name.split(", ").count(), "{}", p.id);
            assert!(p.sha256.len() == 64 && p.size > 20 << 20, "{}", p.id);
        }
        let mut ids: Vec<_> = PACKS.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PACKS.len());
    }

    #[test]
    fn a_language_is_found_by_how_it_begins_first_and_not_once_it_is_added() {
        let names = |v: &View, typed: &str| -> Vec<String> {
            v.find(typed).into_iter().map(|p| p.name.clone()).collect()
        };
        let v = view(&["en-ru-uk"]);
        assert_eq!(names(&v, "vi"), ["Vietnamese", "Lithuanian, Latvian"]);
        assert_eq!(names(&v, " UKR"), Vec::<String>::new(), "that pack is added");
        assert_eq!(names(&v, "").len(), PACKS.len() - 1);
        assert_eq!(v.added().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["en-ru-uk"]);
        assert_eq!(megabytes(33_400_935), 32);
    }

    #[test]
    fn speech_goes_over_plain_http_on_the_persons_own_network_alone() {
        assert_eq!(address(" https://api.openai.com/v1/ ").unwrap(), ADDRESS);
        assert_eq!(address("http://localhost:8000/v1").unwrap(), "http://localhost:8000/v1");
        assert!(address("http://192.168.1.20:8000/v1").is_some());
        for no in [
            "http://example.com/v1",
            "api.openai.com",
            "https://",
            "https://me:pw@a.b/v1",
            "file:///etc/passwd",
            "https://a.b/v1 -o x",
            "http://localhost.evil.com/v1",
            "http://10.evil.com/v1",
        ] {
            assert_eq!(address(no), None, "{no}");
        }
        assert_eq!(host("https://api.openai.com/v1"), "api.openai.com");
        assert_eq!(host("http://localhost:8000/v1"), "localhost");
    }

    #[test]
    fn heard_words_stand_apart_from_the_draft_around_them() {
        assert_eq!(placed("", "Hello.", ""), ("Hello.".into(), 0..6));
        assert_eq!(placed("Now", "show it", ""), ("Now show it".into(), 4..11));
        assert_eq!(placed("Now ", "show", "it"), ("Now show it".into(), 4..8));
        assert_eq!(placed("Now", "", " it"), ("Now it".into(), 3..3));
        assert_eq!(placed("é", "a", ", b").0, "é a, b");
    }

    #[test]
    fn a_project_gives_its_files_names_once() {
        let files = ["src/app/session.rs", "web/session.rs", ".gitignore", "a.c", "src/Voice.tsx"];
        assert_eq!(names(files, 9), ["session.rs", "Voice.tsx"]);
        assert_eq!(names(files, 1), ["session.rs"]);
    }
}
