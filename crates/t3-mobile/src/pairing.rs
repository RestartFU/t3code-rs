use url::Url;

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct Pairing {
    pub host: String,
    pub code: String,
}

fn parameter(source: &str, name: &str) -> Option<String> {
    url::form_urlencoded::parse(source.as_bytes())
        .find(|(key, value)| key == name && !value.is_empty())
        .map(|(_, value)| value.into_owned())
}

fn is_ip_literal(host: &str) -> bool {
    Url::parse(&format!("http://{host}")).is_ok_and(|url| {
        matches!(
            url.host(),
            Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_))
        )
    })
}

/// The address to connect to: IP addresses default to http, names to https.
pub fn base_url(host: &str) -> Result<Url, url::ParseError> {
    let host = host.trim();
    let mut url = if host.contains("://") {
        Url::parse(host)?
    } else {
        let scheme = if is_ip_literal(host) { "http" } else { "https" };
        Url::parse(&format!("{scheme}://{host}"))?
    };
    url.set_query(None);
    url.set_fragment(None);
    url.set_path("/");
    Ok(url)
}

/// Splits a pairing link, or the payload of a pairing QR code, into its address and code.
#[uniffi::export]
pub fn parse_pairing(value: String) -> Pairing {
    let trimmed = value.trim();
    let Ok(url) = Url::parse(trimmed) else {
        return Pairing {
            host: trimmed.to_owned(),
            code: String::new(),
        };
    };
    let query = url.query().unwrap_or_default();
    if let Some(link) = (url.scheme() == "t3code")
        .then(|| parameter(query, "pairingUrl"))
        .flatten()
    {
        return parse_pairing(link);
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Pairing {
            host: trimmed.to_owned(),
            code: String::new(),
        };
    }
    let code = parameter(url.fragment().unwrap_or_default(), "token")
        .or_else(|| parameter(query, "token"))
        .unwrap_or_default();
    let host = parameter(query, "host")
        .filter(|_| !code.is_empty())
        .or_else(|| base_url(trimmed).ok().map(String::from))
        .unwrap_or_else(|| trimmed.to_owned());
    Pairing {
        host: host.trim_end_matches('/').to_owned(),
        code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairing(host: &str, code: &str) -> Pairing {
        Pairing {
            host: host.into(),
            code: code.into(),
        }
    }

    #[test]
    fn reads_the_address_and_code_from_pairing_links() {
        for (link, expected) in [
            (
                "http://192.168.1.4:3773/pair#token=abc",
                pairing("http://192.168.1.4:3773", "abc"),
            ),
            (
                "https://box.example.ts.net/pair?token=abc",
                pairing("https://box.example.ts.net", "abc"),
            ),
            (
                "https://app.example.com/pair?host=https%3A%2F%2Fbox.example%2F#token=abc",
                pairing("https://box.example", "abc"),
            ),
            (
                "t3code://pair?pairingUrl=http%3A%2F%2F10.0.0.2%3A3773%2Fpair%23token%3Dabc",
                pairing("http://10.0.0.2:3773", "abc"),
            ),
            (" 192.168.1.4:3773 ", pairing("192.168.1.4:3773", "")),
        ] {
            assert_eq!(parse_pairing(link.into()), expected, "{link}");
        }
    }

    #[test]
    fn addresses_without_a_scheme_default_like_upstream() {
        assert_eq!(
            base_url("10.0.0.2:3773").unwrap().as_str(),
            "http://10.0.0.2:3773/"
        );
        assert_eq!(
            base_url("[fd7a::1]:3773").unwrap().as_str(),
            "http://[fd7a::1]:3773/"
        );
        assert_eq!(
            base_url("box.example").unwrap().as_str(),
            "https://box.example/"
        );
        assert!(base_url("not a host").is_err());
    }
}
