//! What the person picked, written into `stepstream.txt`.

use anyhow::{ensure, Result};

/// Puts values behind their `name=` and keeps the notes and the length: in
/// the image the file is one piece that can't grow. The file ends in empty
/// lines that make room.
pub fn fill_in(text: &str, values: &[(&str, &str)]) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    for line in text.trim_end().lines() {
        let value = values
            .iter()
            .find(|(key, _)| line.strip_prefix(key).is_some_and(|l| l.starts_with('=')));
        match value {
            Some((key, value)) => {
                let value: String = value.chars().filter(|c| !c.is_control()).collect();
                out.push_str(&format!("{key}={value}"));
            }
            None => out.push_str(line),
        }
        out.push_str("\r\n");
    }
    ensure!(
        out.len() <= text.len(),
        "the Wi-Fi name or a password is too long"
    );
    while out.len() + 2 <= text.len() {
        out.push_str("\r\n");
    }
    while out.len() < text.len() {
        out.push('\n');
    }
    Ok(out)
}

/// Countries for the Wi-Fi, by their two letters.
pub const COUNTRIES: &[(&str, &str)] = &[
    ("AR", "Argentina"),
    ("AU", "Australia"),
    ("AT", "Austria"),
    ("BE", "Belgium"),
    ("BR", "Brazil"),
    ("BG", "Bulgaria"),
    ("CA", "Canada"),
    ("CL", "Chile"),
    ("CO", "Colombia"),
    ("HR", "Croatia"),
    ("CZ", "Czechia"),
    ("DK", "Denmark"),
    ("EE", "Estonia"),
    ("FI", "Finland"),
    ("FR", "France"),
    ("DE", "Germany"),
    ("GR", "Greece"),
    ("HU", "Hungary"),
    ("IS", "Iceland"),
    ("IN", "India"),
    ("ID", "Indonesia"),
    ("IE", "Ireland"),
    ("IL", "Israel"),
    ("IT", "Italy"),
    ("JP", "Japan"),
    ("LV", "Latvia"),
    ("LT", "Lithuania"),
    ("LU", "Luxembourg"),
    ("MY", "Malaysia"),
    ("MX", "Mexico"),
    ("NL", "Netherlands"),
    ("NZ", "New Zealand"),
    ("NO", "Norway"),
    ("PE", "Peru"),
    ("PH", "Philippines"),
    ("PL", "Poland"),
    ("PT", "Portugal"),
    ("RO", "Romania"),
    ("SG", "Singapore"),
    ("SK", "Slovakia"),
    ("SI", "Slovenia"),
    ("ZA", "South Africa"),
    ("KR", "South Korea"),
    ("ES", "Spain"),
    ("SE", "Sweden"),
    ("CH", "Switzerland"),
    ("TW", "Taiwan"),
    ("TH", "Thailand"),
    ("TR", "Türkiye"),
    ("UA", "Ukraine"),
    ("GB", "United Kingdom"),
    ("US", "United States"),
    ("VN", "Vietnam"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_go_in_and_the_length_stays() {
        let text = format!(
            "# wifi_name=note\r\nwifi_name=\r\nwifi_name_old=x\r\nstart=kiosk\r\n{}",
            "\r\n".repeat(40)
        );
        let new = fill_in(
            &text,
            &[("wifi_name", "Häuschen = #1\n"), ("start", "home")],
        )
        .unwrap();
        assert_eq!(new.len(), text.len());
        assert!(new.starts_with(
            "# wifi_name=note\r\nwifi_name=Häuschen = #1\r\nwifi_name_old=x\r\nstart=home\r\n\r\n"
        ));
        assert!(fill_in(&text, &[("wifi_name", &"x".repeat(200))]).is_err());
    }
}
