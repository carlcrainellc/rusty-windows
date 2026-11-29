//! Who may control the RustySessionRouter service.
//!
//! Starting and stopping a service needs rights on the service object. By default only
//! administrators have them, so a plain user can't restart a stuck router. Setup grants the
//! person who installed Rusty (the accounts in `service-users.txt`, see `owners`) exactly start,
//! stop and query on this one service. Not: change the configuration (so they can't point it at
//! another program), delete it, or change who may do what. Other everyday accounts on the PC get
//! nothing: they can't stop the owner's router (and so drop their exit) or even see its state.
//!
//! Setup runs as an administrator; the service itself runs as LocalSystem. That only stays safe
//! when ordinary users can't replace the program files, so setup also makes the install folder
//! read-only for them (see the installer).

pub const SERVICE_NAME: &str = "RustySessionRouter";

/// Rights for each listed account: query status (`LC`, `LO`, `SW`), start (`RP`), stop (`WP`),
/// read the ACL (`RC`) and read the configuration (`CC`).
pub const OWNER_RIGHTS: &str = "CCLCSWRPWPLORC";

/// The DACL for `RustySessionRouter` (SDDL). Written out in full because setting it replaces the old one.
///
/// * `SY` SYSTEM and `BA` administrators: what Windows gives them by default.
/// * each owner SID: [`OWNER_RIGHTS`].
/// * `SU` service accounts: the default read-only rights.
///
/// No ACE for interactive users (`IU`) or any other group: an account that isn't listed has no
/// rights on the service at all. `owners` must already be validated SIDs (`owners::parse`).
pub fn service_sddl(owners: &[String]) -> String {
    let mut s = String::from("D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)");
    for o in owners {
        s.push_str(&format!("(A;;{OWNER_RIGHTS};;;{o})"));
    }
    s.push_str("(A;;CCLCSWLOCRRC;;;SU)");
    s
}

/// Rights letters of each ACE, by trustee, e.g. `("SY", ["CC","LC",...])`.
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
pub fn sdset_args(owners: &[String]) -> Vec<String> {
    vec!["sdset".into(), SERVICE_NAME.into(), service_sddl(owners)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "S-1-5-21-1-2-3-1001";

    fn rights(sddl: &str, t: &str) -> Vec<String> {
        aces(sddl)
            .into_iter()
            .find(|(who, _)| who == t)
            .unwrap_or_else(|| panic!("no ACE for {t}"))
            .1
    }

    #[test]
    fn owner_gets_start_stop_query_and_no_more() {
        let s = service_sddl(&[OWNER.into()]);
        let r = rights(&s, OWNER);
        for want in ["LC", "LO", "RP", "WP"] {
            assert!(r.contains(&want.to_string()), "owner lacks {want}: {r:?}");
        }
        for never in ["DC", "SD", "WD", "WO", "DT", "CR"] {
            assert!(
                !r.contains(&never.to_string()),
                "owner must not have {never}: {r:?}"
            );
        }
    }

    #[test]
    fn nobody_broader_than_the_listed_owners() {
        let s = service_sddl(&[OWNER.into()]);
        let who: Vec<String> = aces(&s).into_iter().map(|a| a.0).collect();
        assert_eq!(who, ["SY", "BA", OWNER, "SU"]);
        assert!(!s.contains("(D;"));
        for broad in ["WD", "AU", "BU", "NU", "AN", "IU"] {
            assert!(
                !who.contains(&broad.to_string()),
                "{broad} must not be granted"
            );
        }
        // SU keeps only read rights.
        for never in ["RP", "WP"] {
            assert!(!rights(&s, "SU").contains(&never.to_string()));
        }
    }

    #[test]
    fn no_owner_means_admins_only() {
        let s = service_sddl(&[]);
        let who: Vec<String> = aces(&s).into_iter().map(|a| a.0).collect();
        assert_eq!(who, ["SY", "BA", "SU"]);
    }

    #[test]
    fn admins_and_system_keep_what_windows_gives_them() {
        let s = service_sddl(&[]);
        let ba = rights(&s, "BA");
        for want in ["CC", "DC", "SD", "WD", "WO", "RP", "WP"] {
            assert!(ba.contains(&want.to_string()));
        }
        assert!(rights(&s, "SY").contains(&"RP".to_string()));
        assert!(!rights(&s, "SY").contains(&"DC".to_string()));
    }

    #[test]
    fn sdset_targets_only_the_router_service() {
        let a = sdset_args(&[]);
        assert_eq!(a[0], "sdset");
        assert_eq!(a[1], "RustySessionRouter");
        assert_ne!(a[1], "RustyNetRestore");
    }
}
