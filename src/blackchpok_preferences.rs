//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PREFERENCES; STATE=IMPLEMENTED_UNVERIFIED
//! BLACKCHPOK_AI: PURPOSE=Persist local non-sensitive user interface preferences.
//! BLACKCHPOK_AI: INVARIANT=Defaults are safe; preferences never grant privileges.
//! BLACKCHPOK_AI: BOUNDARY=LOCAL_UNTRUSTED_TEXT; no secrets or executable content.
//! BLACKCHPOK_AI: HANDOFF=docs/blackchpok_handoff.md
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const BLACKCHPOK_MAX_BYTES: usize = 65536;
const BLACKCHPOK_SERVICE_DRAFT_MAX:usize=8192;
const BLACKCHPOK_FILENAME: &str = "blackchpok_preferences.txt";
static BLACKCHPOK_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlackChpokTheme { Dark, Light, Black }

impl BlackChpokTheme {
    fn blackchpok_encode(self) -> &'static str {
        match self { Self::Dark => "dark", Self::Light => "light", Self::Black => "black" }
    }

    fn blackchpok_decode(value: &str) -> Option<Self> {
        match value { "dark" => Some(Self::Dark), "light" => Some(Self::Light), "black" => Some(Self::Black), _ => None }
    }
}

/// A remembered locator and the exact independently admitted bytes that
/// were last prepared. Preferences are not an admission authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlackChpokHostPreference{
    pub(crate) path:String,
    pub(crate) digest:[u8;32],
    pub(crate) context:Option<u32>,
    pub(crate) model_digest:Option<[u8;32]>,
}
impl BlackChpokHostPreference{
    pub(crate) fn blackchpok_new(path:String,digest:[u8;32])->Option<Self>{
        if path.len()>2048||path.trim()!=path||path.chars().any(char::is_control)
            ||!Path::new(&path).is_absolute()||digest==[0;32]{return None;}
        Some(Self{path,digest,context:None,model_digest:None})
    }
    pub(crate) fn blackchpok_with_context(mut self,context:u32)->Option<Self>{
        if !(512..=131072).contains(&context){return None;}
        self.context=Some(context);Some(self)
    }
    pub(crate) fn blackchpok_with_model(mut self,digest:[u8;32])->Option<Self>{
        if digest==[0;32]{return None;}
        self.model_digest=Some(digest);Some(self)
    }
}

/// Non-authoritative local draft. No passwords, private keys, grants,
/// executable launch on restore, or saved confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlackChpokServicePreference{
    pub(crate) draft:String,
}
impl BlackChpokServicePreference{
    pub(crate) fn blackchpok_new(draft:&str,light:bool)->Option<Self>{
        if draft.len()>BLACKCHPOK_SERVICE_DRAFT_MAX
            ||draft.chars().any(|c|c.is_control()&&c!='\n'){return None;}
        let args:Vec<std::ffi::OsString>=draft.lines().map(std::ffi::OsString::from).collect();
        if args.len()!=if light{16}else{14}{return None;}
        crate::blackchpok_readonly_client::blackchpok_service_check_expected(&args).ok()?;
        Some(Self{draft:draft.lines().collect::<Vec<_>>().join("\n")})
    }
    fn blackchpok_encode(&self)->String{
        // Bounded reversible hex, not encryption. Newlines and equals
        // inside local paths cannot inject additional preference keys.
        const HEX:&[u8;16]=b"0123456789abcdef";
        let mut out=String::with_capacity(self.draft.len()*2);
        for b in self.draft.bytes(){out.push(HEX[(b>>4) as usize] as char);out.push(HEX[(b&15) as usize] as char);}
        out
    }
    fn blackchpok_decode(encoded:&str,light:bool)->Option<Self>{
        if encoded.len()>BLACKCHPOK_SERVICE_DRAFT_MAX*2||encoded.len()%2!=0{return None;}
        fn blackchpok_nibble(b:u8)->Option<u8>{match b{b'0'..=b'9'=>Some(b-b'0'),b'a'..=b'f'=>Some(b-b'a'+10),_=>None}}
        let mut bytes=Vec::with_capacity(encoded.len()/2);
        for pair in encoded.as_bytes().chunks_exact(2){
            bytes.push((blackchpok_nibble(pair[0])?<<4)|blackchpok_nibble(pair[1])?);
        }
        let text=std::str::from_utf8(&bytes).ok()?;
        Self::blackchpok_new(text,light)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlackChpokPreferences {
    pub(crate) archived_chats: std::collections::BTreeSet<u64>,
    pub(crate) language: String,
    pub(crate) theme: BlackChpokTheme,
    pub(crate) visible: [bool; 6],
    pub(crate) panel_sizes: [u32; 6],
    pub(crate) window_size: [u32; 2],
    pub(crate) maximized: bool,
    pub(crate) host_profile:Option<BlackChpokHostPreference>,
    pub(crate) service_profiles:[Option<BlackChpokServicePreference>;2],
}

impl Default for BlackChpokPreferences {
    fn default() -> Self {
        Self {
            language: "en".to_owned(),
            archived_chats:Default::default(),
            theme: BlackChpokTheme::Dark,
            visible: [true, true, false, true, false, true],
            panel_sizes: [118, 244, 194, 376, 120, 85],
            window_size: [1390, 880],
            maximized: false,
            host_profile:None,
            service_profiles:[None,None],
        }
    }
}

impl BlackChpokPreferences {
    fn blackchpok_encode(&self) -> String {
        let visible: String = self.visible.iter().map(|&v| if v { '1' } else { '0' }).collect();
        let sizes = self.panel_sizes.map(|n| n.to_string()).join(",");
        let window = self.window_size.map(|n| n.to_string()).join(",");
        let mut encoded=format!("blackchpok_version=1\nblackchpok_language={}\nblackchpok_theme={}\nblackchpok_visible={}\nblackchpok_panel_sizes={}\nblackchpok_window_size={}\nblackchpok_maximized={}\n",
            self.language, self.theme.blackchpok_encode(), visible, sizes, window, self.maximized);
        if !self.archived_chats.is_empty(){
            let ids=self.archived_chats.iter().map(|id|format!("{id:016x}")).collect::<Vec<_>>();
            encoded.push_str(&format!("blackchpok_archived_chats={}\n",ids.join(",")));
        }
        if let Some(profile)=&self.host_profile{
            encoded.push_str(&format!("blackchpok_host_profile={}\nblackchpok_host_digest={}\n",
                profile.path,crate::blackchpok_os_sha256::blackchpok_hex_sha256(profile.digest)));
            if let Some(context)=profile.context{encoded.push_str(&format!("blackchpok_host_context={context}\n"));}
            if let Some(digest)=profile.model_digest{
                encoded.push_str(&format!("blackchpok_host_model={}\n",crate::blackchpok_os_sha256::blackchpok_hex_sha256(digest)));
            }
        }
        for (key,profile) in ["blackchpok_chain_service","blackchpok_light_service"].into_iter().zip(&self.service_profiles){
            if let Some(profile)=profile{encoded.push_str(&format!("{key}={}\n",profile.blackchpok_encode()));}
        }
        encoded
    }

    fn blackchpok_decode(source: &str) -> Option<Self> {
        if source.len() > BLACKCHPOK_MAX_BYTES { return None; }
        let mut fields = std::collections::BTreeMap::new();
        for line in source.lines() {
            let (key, value) = line.split_once('=')?;
            if fields.insert(key, value).is_some() { return None; }
        }
        if fields.get("blackchpok_version")!=Some(&"1"){return None;}
        let mut archived_chats=std::collections::BTreeSet::new();
        if let Some(ids)=fields.remove("blackchpok_archived_chats"){
            for id in ids.split(','){
                if id.len()!=16||!id.bytes().all(|c|c.is_ascii_hexdigit())||archived_chats.len()>=512
                    ||!archived_chats.insert(u64::from_str_radix(id,16).ok()?){return None;}
            }
        }
        let chain=fields.remove("blackchpok_chain_service").map(|text|BlackChpokServicePreference::blackchpok_decode(text,false));
        let light=fields.remove("blackchpok_light_service").map(|text|BlackChpokServicePreference::blackchpok_decode(text,true));
        let service_profiles=[match chain{Some(value)=>Some(value?),None=>None},match light{Some(value)=>Some(value?),None=>None}];
        let context=fields.remove("blackchpok_host_context").map(str::parse::<u32>).transpose().ok()?;
        let model_digest=match fields.remove("blackchpok_host_model"){
            Some(value)=>Some(crate::blackchpok_os_sha256::blackchpok_parse_sha256(value)?),
            None=>None,
        };
        let host_profile=match (fields.get("blackchpok_host_profile"),fields.get("blackchpok_host_digest")){
            (None,None) if fields.len()==7&&context.is_none()&&model_digest.is_none()=>None,
            (Some(path),Some(digest)) if fields.len()==9=>{
                let saved=BlackChpokHostPreference::blackchpok_new(
                    (*path).to_owned(),crate::blackchpok_os_sha256::blackchpok_parse_sha256(digest)?)?;
                let saved=if let Some(context)=context{saved.blackchpok_with_context(context)?}else{saved};
                Some(if let Some(digest)=model_digest{saved.blackchpok_with_model(digest)?}else{saved})
            }
            _=>return None,
        };
        let language = *fields.get("blackchpok_language")?;
        if !crate::blackchpok_language::blackchpok_valid_code(language) { return None; }
        let visible = *fields.get("blackchpok_visible")?;
        if visible.len() != 6 || !visible.contains('1') || !visible.bytes().all(|b| matches!(b, b'0' | b'1')) { return None; }
        Some(Self {
            language: language.to_owned(),
            archived_chats,
            theme: BlackChpokTheme::blackchpok_decode(fields.get("blackchpok_theme")?)?,
            visible: std::array::from_fn(|i| visible.as_bytes()[i] == b'1'),
            panel_sizes: blackchpok_parse_sizes(fields.get("blackchpok_panel_sizes")?, 44, 8192)?,
            window_size: blackchpok_parse_sizes(fields.get("blackchpok_window_size")?, 100, 16384)?,
            maximized: fields.get("blackchpok_maximized")?.parse().ok()?,
            host_profile,service_profiles,
        })
    }
}


const BLACKCHPOK_SETTLE_DELAY: std::time::Duration = std::time::Duration::from_millis(350);

// BLACKCHPOK_AI: INVARIANT=No save attempt without a new, different preference snapshot.
// An unsuccessful attempt is not retried by a clock or by application shutdown.
pub(crate) struct BlackChpokSavePolicy {
    saved: BlackChpokPreferences,
    observed: BlackChpokPreferences,
    attempted: Option<BlackChpokPreferences>,
    changed_at: std::time::Instant,
}

impl BlackChpokSavePolicy {
    pub(crate) fn blackchpok_new(value: &BlackChpokPreferences) -> Self {
        Self { saved: value.clone(), observed: value.clone(), attempted: None,
            changed_at: std::time::Instant::now() }
    }

    pub(crate) fn blackchpok_observe(&mut self, value: &BlackChpokPreferences, now: std::time::Instant) {
        if self.observed != *value {
            self.observed = value.clone();
            self.changed_at = now;
            self.attempted = None;
        }
    }

    pub(crate) fn blackchpok_pending(&self) -> bool {
        self.observed != self.saved && self.attempted.as_ref() != Some(&self.observed)
    }

    pub(crate) fn blackchpok_delay(&self, now: std::time::Instant, gesture_active: bool) -> Option<std::time::Duration> {
        if !self.blackchpok_pending() { return None; }
        let discrete = self.observed.language != self.saved.language
            || self.observed.theme != self.saved.theme
            || self.observed.visible != self.saved.visible
            || self.observed.maximized != self.saved.maximized;
        if gesture_active { return None; }
        if discrete { return Some(std::time::Duration::ZERO); }
        Some(BLACKCHPOK_SETTLE_DELAY.saturating_sub(now.saturating_duration_since(self.changed_at)))
    }

    pub(crate) fn blackchpok_attempt(&mut self, value: &BlackChpokPreferences, success: bool) {
        self.attempted = Some(value.clone());
        if success { self.saved = value.clone(); }
    }
}

fn blackchpok_parse_sizes<const N: usize>(value: &str, min: u32, max: u32) -> Option<[u32; N]> {
    let mut parts = value.split(',');
    let mut result = [0; N];
    for item in &mut result {
        let n: u32 = parts.next()?.parse().ok()?;
        if !(min..=max).contains(&n) { return None; }
        *item = n;
    }
    if parts.next().is_some() { return None; }
    Some(result)
}

pub(crate) fn blackchpok_preferences_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("BlackChpokIDE").join("RUST");
    #[cfg(target_os = "macos")]
    let root = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/BlackChpokIDE/RUST");
    #[cfg(not(any(windows, target_os = "macos")))]
    let root = match std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
        Some(path) => path,
        None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    }.join("BlackChpokIDE/RUST");
    root.is_absolute().then(|| root.join(BLACKCHPOK_FILENAME))
}

fn blackchpok_regular(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > BLACKCHPOK_MAX_BYTES as u64 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid preference file"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Linked preference file"));
        }
    }
    Ok(())
}

pub(crate) fn blackchpok_load_preferences(path: &Path) -> io::Result<BlackChpokPreferences> {
    match blackchpok_regular(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BlackChpokPreferences::default()),
        Err(error) => return Err(error),
    }
    let bytes = blackchpok_read_bytes(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid preference encoding"))?;
    BlackChpokPreferences::blackchpok_decode(text)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid preferences"))
}

fn blackchpok_read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take((BLACKCHPOK_MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > BLACKCHPOK_MAX_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Preference file too large"));
    }
    Ok(bytes)
}

// Preserve a rejected snapshot before replacement; never silently downgrade a future schema.
fn blackchpok_preserve_rejected(path: &Path) -> io::Result<()> {
    let bytes = blackchpok_read_bytes(path)?;
    if let Ok(text) = std::str::from_utf8(&bytes) {
        if BlackChpokPreferences::blackchpok_decode(text).is_some() { return Ok(()); }
        if text.lines().filter_map(|line| line.strip_prefix("blackchpok_version=")).any(|version| version != "1") {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Unsupported preference schema"));
        }
    }
    let recovery = path.with_file_name("blackchpok_preferences_recovery.txt");
    match OpenOptions::new().write(true).create_new(true).open(&recovery) {
        Ok(mut file) => {
            let result = file.write_all(&bytes).and_then(|_| file.sync_all());
            drop(file);
            if result.is_err() { let _ = fs::remove_file(&recovery); }
            result
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            blackchpok_regular(&recovery)?;
            if blackchpok_read_bytes(&recovery)? == bytes { Ok(()) }
            else { Err(io::Error::new(io::ErrorKind::AlreadyExists, "Different recovery snapshot exists")) }
        }
        Err(error) => Err(error),
    }
}

// BLACKCHPOK_AI: BOUNDARY=LOCAL_FILESYSTEM; replace complete snapshots, never truncate the live file.
// Single-user UI preferences only; this is not a ledger, vault, or hostile-process security boundary.
pub(crate) fn blackchpok_save_preferences(path: &Path, value: &BlackChpokPreferences) -> io::Result<()> {
    let encoded = value.blackchpok_encode();
    if BlackChpokPreferences::blackchpok_decode(&encoded).as_ref() != Some(value) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid preferences"));
    }
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    match blackchpok_regular(path) {
        Ok(()) => {
            // Idempotent storage boundary: even a direct caller cannot rewrite identical bytes.
            if blackchpok_read_bytes(path)? == encoded.as_bytes() { return Ok(()); }
            blackchpok_preserve_rejected(path)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    // Unique create-new file in the same directory; never follow a pre-existing temporary path.
    let (temporary, mut file) = loop {
        let n = BLACKCHPOK_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!("blackchpok_preferences_{}_{}.tmp", std::process::id(), n));
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = file.write_all(encoded.as_bytes()).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&temporary, path));
    if result.is_err() { let _ = fs::remove_file(&temporary); }
    result
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;

    #[test]
    fn blackchpok_chat_archive_round_trip_and_legacy_defaults(){
        let mut prefs=BlackChpokPreferences::default();
        let legacy=prefs.blackchpok_encode();
        assert!(!legacy.contains("archived_chats"));
        assert!(BlackChpokPreferences::blackchpok_decode(&legacy).unwrap().archived_chats.is_empty());
        prefs.archived_chats.extend([1,42,u64::MAX]);
        assert_eq!(BlackChpokPreferences::blackchpok_decode(&prefs.blackchpok_encode()),Some(prefs.clone()));
        assert!(BlackChpokPreferences::blackchpok_decode(&format!("{legacy}blackchpok_archived_chats=0000000000000001,0000000000000001\n")).is_none());
        prefs.archived_chats.clear();
        assert_eq!(prefs.blackchpok_encode(),legacy);
    }
    #[test]
    fn blackchpok_defaults_and_round_trip() {
        let mut value = BlackChpokPreferences::default();
        assert_eq!(value.language, "en");
        value.language = "uk".to_owned();
        value.theme = BlackChpokTheme::Black;
        value.visible[2] = true;
        value.panel_sizes[2] = 257;
        value.window_size = [1800, 900];
        value.maximized = true;
        assert_eq!(BlackChpokPreferences::blackchpok_decode(&value.blackchpok_encode()), Some(value));
    }

    #[test]
    fn blackchpok_service_preferences_are_role_scoped_inert_and_backward_compatible(){
        let root=std::env::temp_dir();
        let exe=root.join(if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"});
        let draft=format!("{}\n{}\nsegmented-offline\n{}\n{}\n{}\n{}\n100\n10\n0\n0\n{}\n{}\nconfirm-segmented-offline\n",
            "11".repeat(32),exe.display(),root.join("config = data").display(),"22".repeat(48),
            root.join("archive").display(),root.join("anchor").display(),"33".repeat(48),"44".repeat(48));
        let mut prefs=BlackChpokPreferences::default();
        assert!(BlackChpokServicePreference::blackchpok_new(&draft,true).is_none());
        assert!(BlackChpokServicePreference::blackchpok_new(&(draft.clone()+"extra\n"),false).is_none());
        let saved=BlackChpokServicePreference::blackchpok_new(&draft,false).unwrap();
        prefs.service_profiles[0]=Some(saved);
        let encoded=prefs.blackchpok_encode();
        assert_eq!(BlackChpokPreferences::blackchpok_decode(&encoded),Some(prefs));
        assert!(BlackChpokPreferences::blackchpok_decode(&encoded.replace("blackchpok_chain_service=","blackchpok_light_service=")).is_none());
        assert!(BlackChpokPreferences::blackchpok_decode(&encoded.replace("blackchpok_chain_service=","blackchpok_chain_service=z")).is_none());
    }
    #[test]
    fn blackchpok_remembered_context_is_optional_bounded_and_profile_bound(){
        let mut value=BlackChpokPreferences::default();
        let original=value.blackchpok_encode();
        assert!(BlackChpokPreferences::blackchpok_decode(&(original+"blackchpok_host_context=2048\n")).is_none());
        let path=std::env::temp_dir().join("profile.txt").to_string_lossy().into_owned();
        let saved=BlackChpokHostPreference::blackchpok_new(path,[7;32]).unwrap();
        assert!(saved.clone().blackchpok_with_context(0).is_none());
        value.host_profile=saved.blackchpok_with_context(8192).and_then(|p|p.blackchpok_with_model([9;32]));
        let encoded=value.blackchpok_encode();
        assert_eq!(BlackChpokPreferences::blackchpok_decode(&encoded),Some(value));
        assert!(BlackChpokPreferences::blackchpok_decode(&encoded.replace("context=8192","context=131073")).is_none());
    }
    #[test]
    fn blackchpok_remembered_host_is_optional_and_exact(){
        let mut value=BlackChpokPreferences::default();
        let original=value.blackchpok_encode();
        assert!(BlackChpokPreferences::blackchpok_decode(&original).unwrap().host_profile.is_none());
        let path=std::env::temp_dir().join("blackchpok_agent_profile.txt").to_string_lossy().into_owned();
        value.host_profile=BlackChpokHostPreference::blackchpok_new(path,[7;32]);
        assert!(value.host_profile.is_some());
        let encoded=value.blackchpok_encode();
        assert_eq!(BlackChpokPreferences::blackchpok_decode(&encoded),Some(value));
        let malformed=encoded.replace(&"07".repeat(32),&"00".repeat(32));
        assert!(BlackChpokPreferences::blackchpok_decode(&malformed).is_none());
        assert!(BlackChpokPreferences::blackchpok_decode(&format!("{original}blackchpok_host_profile=/tmp/profile\n")).is_none());
        assert!(BlackChpokHostPreference::blackchpok_new("relative".into(),[7;32]).is_none());
        assert!(BlackChpokHostPreference::blackchpok_new("/tmp/profile\nother".into(),[7;32]).is_none());
    }
    #[test]
    fn blackchpok_invalid_snapshots_fail_closed() {
        let text = BlackChpokPreferences::default().blackchpok_encode();
        for bad in [
            text.replace("blackchpok_language=en", "blackchpok_language=../it"),
            text.replace("blackchpok_visible=110101", "blackchpok_visible=000000"),
            text.replace("blackchpok_window_size=1390,880", "blackchpok_window_size=0,880"),
            text.replace("blackchpok_version=1", "blackchpok_version=2"),
            format!("{text}blackchpok_theme=light\n"),
        ] { assert!(BlackChpokPreferences::blackchpok_decode(&bad).is_none()); }
        assert!(BlackChpokPreferences::blackchpok_decode(&"x".repeat(BLACKCHPOK_MAX_BYTES + 1)).is_none());
    }

    #[test]
    fn blackchpok_save_and_reload_preferences() {
        let root = std::env::temp_dir().join(format!("blackchpok_preferences_test_{}_{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let path = root.join(BLACKCHPOK_FILENAME);
        assert_eq!(blackchpok_load_preferences(&path).unwrap(), BlackChpokPreferences::default());
        let mut value = BlackChpokPreferences::default();
        blackchpok_save_preferences(&path, &value).unwrap();
        value.language = "uk".to_owned();
        value.theme = BlackChpokTheme::Light;
        blackchpok_save_preferences(&path, &value).unwrap();
        assert_eq!(blackchpok_load_preferences(&path).unwrap(), value);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn blackchpok_recovery_preserves_corruption_and_future_schema() {
        let root = std::env::temp_dir().join(format!("blackchpok_recovery_test_{}_{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let path = root.join(BLACKCHPOK_FILENAME);
        let recovery = root.join("blackchpok_preferences_recovery.txt");
        fs::write(&path, b"broken").unwrap();
        assert!(blackchpok_load_preferences(&path).is_err());
        blackchpok_save_preferences(&path, &BlackChpokPreferences::default()).unwrap();
        assert_eq!(fs::read(&recovery).unwrap(), b"broken");
        let future = BlackChpokPreferences::default().blackchpok_encode().replace("blackchpok_version=1", "blackchpok_version=2");
        fs::write(&path, &future).unwrap();
        assert!(blackchpok_save_preferences(&path, &BlackChpokPreferences::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), future);
        fs::remove_file(path).unwrap();
        fs::remove_file(recovery).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn blackchpok_no_idle_writes_or_failed_retry() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let mut value = BlackChpokPreferences::default();
        let mut policy = BlackChpokSavePolicy::blackchpok_new(&value);
        for frame in 0..10_000 {
            let now = start + Duration::from_millis(frame);
            policy.blackchpok_observe(&value, now);
            assert_eq!(policy.blackchpok_delay(now, false), None);
        }
        value.language = "uk".to_owned();
        policy.blackchpok_observe(&value, start);
        assert_eq!(policy.blackchpok_delay(start, false), Some(Duration::ZERO));
        policy.blackchpok_attempt(&value, false);
        assert!(!policy.blackchpok_pending());
        assert_eq!(policy.blackchpok_delay(start + Duration::from_secs(3600), false), None);
        value.theme = BlackChpokTheme::Light;
        policy.blackchpok_observe(&value, start);
        assert_eq!(policy.blackchpok_delay(start, false), Some(Duration::ZERO));
        policy.blackchpok_attempt(&value, true);
        assert!(!policy.blackchpok_pending());
    }

    #[test]
    fn blackchpok_geometry_coalesces_and_reverted_changes_do_not_write() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let defaults = BlackChpokPreferences::default();
        let mut value = defaults.clone();
        let mut policy = BlackChpokSavePolicy::blackchpok_new(&defaults);
        for i in 0..100 {
            value.panel_sizes[0] = 200 + i;
            let now = start + Duration::from_millis(u64::from(i) * 50);
            policy.blackchpok_observe(&value, now);
            assert_eq!(policy.blackchpok_delay(now + Duration::from_secs(1), true), None);
        }
        let end = start + Duration::from_millis(4950);
        assert_eq!(policy.blackchpok_delay(end, false), Some(Duration::from_millis(350)));
        assert_eq!(policy.blackchpok_delay(end + Duration::from_millis(350), false), Some(Duration::ZERO));
        policy.blackchpok_attempt(&value, true);
        assert!(!policy.blackchpok_pending());
        let saved = value.clone();
        value.window_size[0] += 1;
        policy.blackchpok_observe(&value, end);
        policy.blackchpok_observe(&saved, end);
        assert!(!policy.blackchpok_pending());
    }
}
