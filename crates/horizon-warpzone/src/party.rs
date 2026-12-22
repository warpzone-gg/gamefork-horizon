//! Warpzone fork: the launcher's local party (`WARPZONE_PARTY`, Warpzone 0.3.49): every seat
//! with its account and the controller it picked in "Who plays?", so each seat plays at its
//! own controller without pressing anything. Read here rather than through a newer kit.

use serde::Deserialize;

/// The environment variable: `[{"account": "a1b2c3d4", "device": "pad:<SDL GUID>#<n>",
/// "seat": 0}, …]` (`""` for a guest's account, `keyboard` for keyboard and mouse).
pub const ENV: &str = "WARPZONE_PARTY";

#[derive(Debug, Deserialize)]
struct Raw {
    #[serde(default)]
    account: String,
    #[serde(default)]
    device: String,
    #[serde(default)]
    seat: u32,
}

/// One seat of the party, in seat order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    /// The local account id (`primary`, `a1b2c3d4`); empty for a guest.
    pub account: String,
    /// Its controller: the model's SDL GUID (gilrs' `uuid`) and which of the connected
    /// controllers of that model it is (0 = the first); `None` for keyboard and mouse.
    pub pad: Option<([u8; 16], usize)>,
}

/// The party in `json`, sorted by seat; empty when there is none or it doesn't parse.
pub fn parse(json: &str) -> Vec<Seat> {
    let Ok(mut raw) = serde_json::from_str::<Vec<Raw>>(json) else {
        return Vec::new();
    };
    raw.sort_by_key(|r| r.seat);
    raw.into_iter()
        .map(|r| Seat {
            account: r.account,
            pad: pad(&r.device),
        })
        .collect()
}

/// This start's party (`WARPZONE_PARTY`), when Warpzone is on.
pub fn from_env() -> Vec<Seat> {
    if !crate::enabled() {
        return Vec::new();
    }
    std::env::var(ENV).map(|j| parse(&j)).unwrap_or_default()
}

/// `pad:<32 hex digits>#<n>` (or without `#<n>`: the first of the model).
fn pad(device: &str) -> Option<([u8; 16], usize)> {
    let rest = device.strip_prefix("pad:")?;
    let (guid, n) = match rest.split_once('#') {
        Some((g, n)) => (g, n.parse().ok()?),
        None => (rest, 0),
    };
    let bytes = hex::decode(guid).ok()?;
    Some((bytes.try_into().ok()?, n))
}

/// Which of `connected` (pad id and model GUID, in the system's order) is the seat's
/// controller: the `n`-th of its model, or the only one of its model when the launcher counted
/// differently. `taken` pads are another player's already.
pub fn pick<Id: Copy + PartialEq>(
    seat: ([u8; 16], usize),
    connected: &[(Id, [u8; 16])],
    taken: &[Id],
) -> Option<Id> {
    let (model, n) = seat;
    let same: Vec<Id> = connected
        .iter()
        .filter(|(_, m)| *m == model)
        .map(|(id, _)| *id)
        .collect();
    let id = match same.as_slice() {
        [only] => *only,
        all => *all.get(n)?,
    };
    (!taken.contains(&id)).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seats_come_in_order_with_their_controllers() {
        let json = r#"[
            {"account": "814f9271", "device": "pad:030000005e0400008e02000014010000#1", "seat": 1},
            {"account": "primary", "device": "pad:030000005e0400008e02000014010000#0", "seat": 0},
            {"account": "", "device": "keyboard", "seat": 2}
        ]"#;
        let seats = parse(json);
        let xbox: [u8; 16] = hex::decode("030000005e0400008e02000014010000")
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!(
            seats,
            [
                Seat {
                    account: "primary".into(),
                    pad: Some((xbox, 0))
                },
                Seat {
                    account: "814f9271".into(),
                    pad: Some((xbox, 1))
                },
                Seat {
                    account: String::new(),
                    pad: None
                },
            ]
        );
        // Two of the model connected: the second is seat 2's; with one, it is that one.
        let other = [9u8; 16];
        let connected = [(4, other), (5, xbox), (7, xbox)];
        assert_eq!(pick((xbox, 1), &connected, &[]), Some(7));
        assert_eq!(pick((xbox, 0), &connected, &[5]), None);
        assert_eq!(pick((xbox, 3), &[(5, xbox)], &[]), Some(5));
        assert!(parse("not json").is_empty());
    }
}
