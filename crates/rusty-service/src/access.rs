//! Who may control the RustySessionRouter service.
//!
//! Starting and stopping a service needs rights on the service object. By default only
//! administrators have them, so a plain user can't restart a stuck router. Setup grants everyday
//! (interactive) users exactly start, stop and query on this one service. Not: change the
//! configuration (so they can't point it at another program), delete it, or change who may do what.
//!
//! Setup runs as an administrator; the service itself runs as LocalSystem. That only stays safe
//! when ordinary users can't replace the program files, so setup also makes the install folder
//! read-only for them (see the installer).

pub const SERVICE_NAME: &str = "RustySessionRouter";

/// The DACL for `RustySessionRouter` (SDDL). Written out in full because setting it replaces the old one.
///
/// * `SY` SYSTEM and `BA` administrators: what Windows gives them by default.
/// * `IU` interactive users: query status (`LC`, `LO`, `SW`), start (`RP`), stop (`WP`), read the ACL (`RC`),
///   and read the configuration (`CC`, which Windows already gives them).
/// * `SU` service accounts: the default read-only rights.
pub const SERVICE_SDDL: &str = "D:\
(A;;CCLCSWRPWPDTLOCRRC;;;SY)\
(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)\
(A;;CCLCSWRPWPLORC;;;IU)\
(A;;CCLCSWLOCRRC;;;SU)";

/// Rights letters of each ACE, by trustee, e.g. `("IU", ["CC","LC",...])`.
pub fn aces(sddl: &str) -> Vec<(String, Vec<String>)> {
    sddl.trim_start_matches("D:")
        .split('(')
        .filter(|a| !a.is_empty())
        .map(|a| {
            let f: Vec<&str> = a.trim_end_matches(')').split(';').collect();
            let rights: Vec<String> = f[2]
                .as_bytes()
                .chunks(2)
                .map(|c| String::from_utf8_lossy(c).into_owned())
                .collect();
            (f[5].to_string(), rights)
        })
        .collect()
}

/// `sc.exe sdset` arguments that apply the DACL.
pub fn sdset_args() -> Vec<String> {
    vec!["sdset".into(), SERVICE_NAME.into(), SERVICE_SDDL.into()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rights(t: &str) -> Vec<String> {
        aces(SERVICE_SDDL)
            .into_iter()
            .find(|(who, _)| who == t)
            .unwrap_or_else(|| panic!("no ACE for {t}"))
            .1
    }

    #[test]
    fn everyday_users_get_start_stop_query_and_no_more() {
        let r = rights("IU");
        for want in ["LC", "LO", "RP", "WP"] {
            assert!(r.contains(&want.to_string()), "IU lacks {want}: {r:?}");
        }
        for never in ["DC", "SD", "WD", "WO", "DT", "CR"] {
            assert!(!r.contains(&never.to_string()), "IU must not have {never}: {r:?}");
        }
    }

    #[test]
    fn only_interactive_users_are_added_nobody_broader() {
        let who: Vec<String> = aces(SERVICE_SDDL).into_iter().map(|a| a.0).collect();
        assert_eq!(who, ["SY", "BA", "IU", "SU"]);
        assert!(SERVICE_SDDL.matches("(A;").count() == 4 && !SERVICE_SDDL.contains("(D;"));
        for broad in ["WD", "AU", "BU", "NU", "AN"] {
            assert!(!who.contains(&broad.to_string()), "{broad} must not be granted");
        }
    }

    #[test]
    fn admins_and_system_keep_what_windows_gives_them() {
        let ba = rights("BA");
        for want in ["CC", "DC", "SD", "WD", "WO", "RP", "WP"] {
            assert!(ba.contains(&want.to_string()));
        }
        assert!(rights("SY").contains(&"RP".to_string()));
        assert!(!rights("SY").contains(&"DC".to_string()));
    }

    #[test]
    fn sdset_targets_only_the_router_service() {
        let a = sdset_args();
        assert_eq!(a[0], "sdset");
        assert_eq!(a[1], "RustySessionRouter");
        assert_ne!(a[1], "RustyNetRestore");
    }
}
