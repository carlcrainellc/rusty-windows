//! Who, besides administrators and SYSTEM, may start, stop and query the RustySessionRouter
//! service: the person who installed Rusty (and anyone an administrator adds later).
//!
//! The list lives in `service-users.txt` next to the program, in the install folder that only
//! administrators can change. Setup adds the account signed in to the Windows session it runs
//! in, so with an over-the-shoulder UAC prompt (an admin's password typed for an everyday user)
//! it's the everyday user who gets the Restart button, not the admin. Updates keep the list
//! as it is and add nobody; an administrator adds more with `grant-user-control --user NAME`.

use std::path::Path;

pub const FILE: &str = "service-users.txt";

/// A SID in string form, such as `S-1-5-21-1-2-3-1001`.
pub fn is_sid(s: &str) -> bool {
    let mut parts = s.split('-');
    if !parts.next().is_some_and(|p| p.eq_ignore_ascii_case("S")) || parts.next() != Some("1") {
        return false;
    }
    let rest: Vec<&str> = parts.collect();
    rest.len() >= 2
        && rest.len() <= 16
        && rest
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 20 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Groups of many accounts: listing one would hand the service to everybody in it.
pub fn is_group_of_many(sid: &str) -> bool {
    matches!(
        sid,
        "S-1-1-0"         // Everyone
            | "S-1-5-11"  // Authenticated Users
            | "S-1-5-4"   // INTERACTIVE
            | "S-1-5-32-545" // Users
            | "S-1-5-32-546" // Guests
            | "S-1-5-2"   // NETWORK
            | "S-1-5-7"   // Anonymous
            | "S-1-5-6"   // SERVICE
            | "S-1-5-1"   // DIALUP
            | "S-1-2-0"   // LOCAL
            | "S-1-2-1"   // CONSOLE LOGON
            | "S-1-5-113" // Local account
            | "S-1-5-114"
    )
}

/// One account: its SID and, for people reading the file, its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub sid: String,
    pub name: String,
}

/// `service-users.txt`: one account per line, `SID  name`; `#` starts a comment. A line that
/// isn't a single account's SID is an error, so a typo can't be mistaken for something else.
pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let mut out: Vec<Entry> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim_start_matches('\u{feff}');
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (sid, name) = match line.split_once(char::is_whitespace) {
            Some((s, n)) => (s, n.trim()),
            None => (line, ""),
        };
        if !is_sid(sid) {
            return Err(format!(
                "{FILE} line {}: \"{sid}\" isn't a Windows account SID",
                i + 1
            ));
        }
        let sid = sid.to_ascii_uppercase();
        if is_group_of_many(&sid) {
            return Err(format!(
                "{FILE} line {}: {sid} is a group of many accounts; list single accounts",
                i + 1
            ));
        }
        if !out.iter().any(|e| e.sid == sid) {
            out.push(Entry {
                sid,
                name: name.to_string(),
            });
        }
    }
    Ok(out)
}

pub fn format(entries: &[Entry]) -> String {
    let mut s = String::from(
        "# Accounts that may start, stop and restart Session Router (Rusty) without admin rights.\r\n\
         # Administrators always may. Setup adds the person who installed it. To add another account\r\n\
         # (admin PowerShell): .\\rusty-service.exe grant-user-control --user NAME\r\n",
    );
    for e in entries {
        s.push_str(&e.sid);
        if !e.name.is_empty() {
            s.push_str("  ");
            s.push_str(&e.name);
        }
        s.push_str("\r\n");
    }
    s
}

pub fn load(path: &Path) -> Result<Vec<Entry>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => parse(&t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("can't read {}: {e}", path.display())),
    }
}

/// `entries` plus `add` (unless it's already there, is SYSTEM, or is a group). True if it changed.
pub fn add(entries: &mut Vec<Entry>, add: Entry) -> bool {
    let sid = add.sid.to_ascii_uppercase();
    if sid == "S-1-5-18" || !is_sid(&sid) || is_group_of_many(&sid) {
        return false;
    }
    if entries.iter().any(|e| e.sid == sid) {
        return false;
    }
    entries.push(Entry {
        sid,
        name: add.name,
    });
    true
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::Entry;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL};
    use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
    use windows::Win32::Security::{
        GetTokenInformation, LookupAccountNameW, LookupAccountSidW, TokenUser, PSID, SID_NAME_USE,
        TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::System::RemoteDesktop::{
        ProcessIdToSessionId, WTSDomainName, WTSFreeMemory, WTSGetActiveConsoleSessionId,
        WTSQuerySessionInformationW, WTSUserName, WTS_CURRENT_SERVER_HANDLE, WTS_INFO_CLASS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, OpenProcessToken,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn sid_string(psid: PSID) -> Result<String, String> {
        unsafe {
            let mut s = PWSTR::null();
            ConvertSidToStringSidW(psid, &mut s).map_err(|e| e.to_string())?;
            let out = s.to_string().map_err(|e| e.to_string());
            let _ = LocalFree(Some(HLOCAL(s.0 as _)));
            out
        }
    }

    /// `DOMAIN\name` (or `name`) -> SID and full name.
    pub fn lookup_name(name: &str) -> Result<Entry, String> {
        let w = wide(name);
        let mut sid = vec![0u8; 256];
        let mut sid_len = sid.len() as u32;
        let mut dom = vec![0u16; 256];
        let mut dom_len = dom.len() as u32;
        let mut use_ = SID_NAME_USE::default();
        unsafe {
            LookupAccountNameW(
                PCWSTR::null(),
                PCWSTR(w.as_ptr()),
                Some(PSID(sid.as_mut_ptr() as _)),
                &mut sid_len,
                Some(PWSTR(dom.as_mut_ptr())),
                &mut dom_len,
                &mut use_,
            )
            .map_err(|_| format!("no Windows account called \"{name}\""))?;
        }
        let s = sid_string(PSID(sid.as_mut_ptr() as _))?;
        Ok(Entry {
            name: name_of(&s).unwrap_or_else(|| name.to_string()),
            sid: s,
        })
    }

    /// SID -> `DOMAIN\name`, if Windows knows it.
    pub fn name_of(sid: &str) -> Option<String> {
        let w = wide(sid);
        unsafe {
            let mut p = PSID::default();
            ConvertStringSidToSidW(PCWSTR(w.as_ptr()), &mut p).ok()?;
            let mut name = vec![0u16; 256];
            let mut nlen = name.len() as u32;
            let mut dom = vec![0u16; 256];
            let mut dlen = dom.len() as u32;
            let mut use_ = SID_NAME_USE::default();
            let r = LookupAccountSidW(
                PCWSTR::null(),
                p,
                Some(PWSTR(name.as_mut_ptr())),
                &mut nlen,
                Some(PWSTR(dom.as_mut_ptr())),
                &mut dlen,
                &mut use_,
            );
            let _ = LocalFree(Some(HLOCAL(p.0)));
            r.ok()?;
            let n = String::from_utf16_lossy(&name[..nlen as usize]);
            let d = String::from_utf16_lossy(&dom[..dlen as usize]);
            Some(if d.is_empty() { n } else { format!("{d}\\{n}") })
        }
    }

    /// The account this program runs as.
    pub fn current_user() -> Result<Entry, String> {
        unsafe {
            let mut tok = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok)
                .map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; 512];
            let mut len = 0u32;
            let r = GetTokenInformation(
                tok,
                TokenUser,
                Some(buf.as_mut_ptr() as _),
                buf.len() as u32,
                &mut len,
            );
            let _ = windows::Win32::Foundation::CloseHandle(tok);
            r.map_err(|e| e.to_string())?;
            let tu = &*(buf.as_ptr() as *const TOKEN_USER);
            let s = sid_string(tu.User.Sid)?;
            Ok(Entry {
                name: name_of(&s).unwrap_or_default(),
                sid: s,
            })
        }
    }

    fn wts_string(session: u32, class: WTS_INFO_CLASS) -> Option<String> {
        unsafe {
            let mut p = PWSTR::null();
            let mut n = 0u32;
            WTSQuerySessionInformationW(
                Some(WTS_CURRENT_SERVER_HANDLE),
                session,
                class,
                &mut p,
                &mut n,
            )
            .ok()?;
            let s = p.to_string().ok();
            WTSFreeMemory(p.0 as _);
            s.filter(|s| !s.is_empty())
        }
    }

    /// The person signed in to the Windows session this program runs in (with an
    /// over-the-shoulder UAC prompt that's the everyday user, not the admin who approved it),
    /// or at the console when this runs in session 0.
    pub fn session_user() -> Option<Entry> {
        let mut sess = 0u32;
        let ok = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut sess).is_ok() };
        // Session 0 (a service, a remote shell): fall back to whoever is at the console.
        let s = if ok && sess != 0 {
            sess
        } else {
            unsafe { WTSGetActiveConsoleSessionId() }
        };
        if s == 0xFFFF_FFFF {
            return None;
        }
        let user = wts_string(s, WTSUserName)?;
        let full = match wts_string(s, WTSDomainName) {
            Some(d) => format!("{d}\\{user}"),
            None => user,
        };
        lookup_name(&full).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sids() {
        assert!(is_sid("S-1-5-21-1004336348-1177238915-682003330-1001"));
        for bad in [
            "",
            "S-1",
            "S-1-5",
            "S-2-5-18",
            "S-1-5-x",
            "S-1-5-18)(A;;GA;;;WD",
        ] {
            assert!(!is_sid(bad), "{bad}");
        }
    }

    #[test]
    fn file_round_trip_and_junk() {
        let mut v = Vec::new();
        assert!(add(
            &mut v,
            Entry {
                sid: "S-1-5-21-1-2-3-1001".into(),
                name: "PC\\max".into()
            }
        ));
        assert!(!add(
            &mut v,
            Entry {
                sid: "s-1-5-21-1-2-3-1001".into(),
                name: String::new()
            }
        ));
        assert!(!add(
            &mut v,
            Entry {
                sid: "S-1-5-18".into(),
                name: "SYSTEM".into()
            }
        ));
        assert!(!add(
            &mut v,
            Entry {
                sid: "S-1-5-4".into(),
                name: "INTERACTIVE".into()
            }
        ));
        let t = format(&v);
        assert_eq!(parse(&t).unwrap(), v);
        assert!(parse("hello\n").is_err());
        assert!(parse("S-1-1-0 Everyone\n").is_err());
        assert!(parse("S-1-5-11\n").is_err());
        assert_eq!(
            parse("\u{feff}# c\n\nS-1-5-21-1-2-3-4  PC\\a b # x\n").unwrap()[0].name,
            "PC\\a b"
        );
    }
}
