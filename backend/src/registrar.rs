//! Domain registrars. `local` hands out `*.localhost` names (browsers resolve
//! them to 127.0.0.1, so the whole flow works on a laptop); `namecheap` talks
//! to the Namecheap XML API (sandbox by default).

use std::time::Duration;

use chrono::{DateTime, Months, Utc};
use serde::Serialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Serialize)]
pub struct Availability {
    pub name: String,
    pub available: bool,
    pub premium: bool,
    pub price: Option<f64>,
    pub currency: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RegistrarInfo {
    pub provider: &'static str,
    pub sandbox: bool,
    /// True when registering spends real money.
    pub charges: bool,
    pub local_suffix: Option<String>,
    pub public_ip: Option<String>,
}

pub struct Registered {
    pub expires_at: Option<DateTime<Utc>>,
}

pub enum Registrar {
    Local { suffix: String },
    Namecheap(Namecheap),
}

/// Lowercases and validates a fully qualified domain name.
pub fn normalize_domain(raw: &str) -> AppResult<String> {
    let name = raw.trim().trim_end_matches('.').to_lowercase();
    let labels: Vec<&str> = name.split('.').collect();
    let label_ok = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && l.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    let tld_ok = labels
        .last()
        .map(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_lowercase()))
        .unwrap_or(false);
    if name.len() > 253 || labels.len() < 2 || !labels.iter().all(label_ok) || !tld_ok {
        return Err(AppError::BadRequest(format!(
            "'{raw}' is not a valid domain name"
        )));
    }
    Ok(name)
}

impl Registrar {
    pub fn from_env() -> Result<Self, String> {
        match std::env::var("REGISTRAR")
            .unwrap_or_else(|_| "local".into())
            .as_str()
        {
            "local" => Ok(Registrar::Local {
                suffix: "localhost".into(),
            }),
            "namecheap" => Namecheap::from_env().map(Registrar::Namecheap),
            other => Err(format!(
                "unknown REGISTRAR '{other}' (use local or namecheap)"
            )),
        }
    }

    pub fn provider(&self) -> &'static str {
        match self {
            Registrar::Local { .. } => "local",
            Registrar::Namecheap(_) => "namecheap",
        }
    }

    pub fn info(&self, public_ip: Option<&str>) -> RegistrarInfo {
        match self {
            Registrar::Local { suffix } => RegistrarInfo {
                provider: "local",
                sandbox: false,
                charges: false,
                local_suffix: Some(suffix.clone()),
                public_ip: public_ip.map(str::to_owned),
            },
            Registrar::Namecheap(nc) => RegistrarInfo {
                provider: "namecheap",
                sandbox: nc.sandbox,
                charges: !nc.sandbox,
                local_suffix: None,
                public_ip: public_ip.map(str::to_owned),
            },
        }
    }

    pub async fn check(&self, name: &str) -> AppResult<Availability> {
        match self {
            Registrar::Local { suffix } => {
                let ok = name.ends_with(&format!(".{suffix}"));
                Ok(Availability {
                    name: name.to_owned(),
                    available: ok,
                    premium: false,
                    price: ok.then_some(0.0),
                    currency: ok.then(|| "USD".into()),
                    reason: (!ok)
                        .then(|| format!("the local registrar only issues *.{suffix} names")),
                })
            }
            Registrar::Namecheap(nc) => nc.check(name).await,
        }
    }

    pub async fn register(&self, name: &str, years: i32) -> AppResult<Registered> {
        match self {
            Registrar::Local { .. } => Ok(Registered {
                expires_at: Utc::now().checked_add_months(Months::new(12 * years as u32)),
            }),
            Registrar::Namecheap(nc) => nc.register(name, years).await,
        }
    }

    /// Point the apex and `www` A records at `ip`.
    pub async fn point_to(&self, name: &str, ip: &str) -> AppResult<()> {
        match self {
            Registrar::Local { .. } => Ok(()),
            Registrar::Namecheap(nc) => nc.set_a_records(name, ip).await,
        }
    }
}

// ---------------------------------------------------------------- namecheap

pub struct Namecheap {
    http: reqwest::Client,
    endpoint: String,
    api_user: String,
    api_key: String,
    username: String,
    client_ip: String,
    sandbox: bool,
    allow_purchases: bool,
}

const CONTACT_FIELDS: &[(&str, &str)] = &[
    ("FirstName", "REGISTRANT_FIRST_NAME"),
    ("LastName", "REGISTRANT_LAST_NAME"),
    ("Address1", "REGISTRANT_ADDRESS1"),
    ("City", "REGISTRANT_CITY"),
    ("StateProvince", "REGISTRANT_STATE"),
    ("PostalCode", "REGISTRANT_POSTAL_CODE"),
    ("Country", "REGISTRANT_COUNTRY"),
    ("Phone", "REGISTRANT_PHONE"),
    ("EmailAddress", "REGISTRANT_EMAIL"),
];

fn required_env(key: &str) -> Result<String, String> {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| format!("{key} must be set when REGISTRAR=namecheap"))
}

fn env_flag(key: &str, default: bool) -> bool {
    std::env::var(key)
        .map(|v| matches!(v.trim().to_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(default)
}

/// Splits `example.co.uk` into (`example`, `co.uk`).
fn split_sld_tld(name: &str) -> AppResult<(&str, &str)> {
    name.split_once('.')
        .ok_or_else(|| AppError::BadRequest(format!("'{name}' has no TLD")))
}

impl Namecheap {
    fn from_env() -> Result<Self, String> {
        let sandbox = env_flag("NAMECHEAP_SANDBOX", true);
        let api_user = required_env("NAMECHEAP_API_USER")?;
        Ok(Namecheap {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                .build()
                .map_err(|e| e.to_string())?,
            endpoint: if sandbox {
                "https://api.sandbox.namecheap.com/xml.response".into()
            } else {
                "https://api.namecheap.com/xml.response".into()
            },
            username: std::env::var("NAMECHEAP_USERNAME").unwrap_or_else(|_| api_user.clone()),
            api_user,
            api_key: required_env("NAMECHEAP_API_KEY")?,
            client_ip: required_env("NAMECHEAP_CLIENT_IP")?,
            sandbox,
            allow_purchases: env_flag("REGISTRAR_ALLOW_PURCHASES", false),
        })
    }

    /// Runs one API command and returns the raw XML after checking `Status`.
    async fn call(&self, command: &str, params: Vec<(String, String)>) -> AppResult<String> {
        let mut form: Vec<(String, String)> = vec![
            ("ApiUser".into(), self.api_user.clone()),
            ("ApiKey".into(), self.api_key.clone()),
            ("UserName".into(), self.username.clone()),
            ("ClientIp".into(), self.client_ip.clone()),
            ("Command".into(), command.into()),
        ];
        form.extend(params);

        let body = self
            .http
            .post(&self.endpoint)
            .form(&form)
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("registrar unreachable: {e}")))?
            .text()
            .await
            .map_err(|e| AppError::Internal(format!("registrar response: {e}")))?;

        let doc = roxmltree::Document::parse(&body)
            .map_err(|e| AppError::Internal(format!("registrar sent invalid XML: {e}")))?;
        if doc.root_element().attribute("Status") != Some("OK") {
            let errors: Vec<String> = doc
                .descendants()
                .filter(|n| n.has_tag_name("Error"))
                .filter_map(|n| n.text().map(str::to_owned))
                .collect();
            return Err(AppError::BadRequest(format!(
                "registrar: {}",
                errors.join("; ")
            )));
        }
        Ok(body)
    }

    async fn check(&self, name: &str) -> AppResult<Availability> {
        let xml = self
            .call(
                "namecheap.domains.check",
                vec![("DomainList".into(), name.into())],
            )
            .await?;
        let doc =
            roxmltree::Document::parse(&xml).map_err(|e| AppError::Internal(e.to_string()))?;
        let node = doc
            .descendants()
            .find(|n| n.has_tag_name("DomainCheckResult"))
            .ok_or_else(|| AppError::Internal("registrar: missing DomainCheckResult".into()))?;

        let available = node.attribute("Available") == Some("true");
        let premium = node.attribute("IsPremiumName") == Some("true");
        let mut price = None;
        let mut currency = None;
        if premium {
            price = node
                .attribute("PremiumRegistrationPrice")
                .and_then(|p| p.parse().ok());
            currency = Some("USD".to_string());
        } else if available {
            if let Ok((_, tld)) = split_sld_tld(name) {
                if let Ok(Some((p, c))) = self.tld_price(tld).await {
                    price = Some(p);
                    currency = Some(c);
                }
            }
        }
        Ok(Availability {
            name: name.to_owned(),
            available,
            premium,
            price,
            currency,
            reason: (!available).then(|| "already registered".into()),
        })
    }

    /// One-year registration price for a TLD.
    async fn tld_price(&self, tld: &str) -> AppResult<Option<(f64, String)>> {
        let xml = self
            .call(
                "namecheap.users.getPricing",
                vec![
                    ("ProductType".into(), "DOMAIN".into()),
                    ("ProductCategory".into(), "REGISTER".into()),
                    ("ProductName".into(), tld.to_uppercase()),
                ],
            )
            .await?;
        let doc =
            roxmltree::Document::parse(&xml).map_err(|e| AppError::Internal(e.to_string()))?;
        let price = doc
            .descendants()
            .filter(|n| n.has_tag_name("Product"))
            .filter(|n| {
                n.attribute("Name")
                    .map(|v| v.eq_ignore_ascii_case(tld))
                    .unwrap_or(false)
            })
            .flat_map(|p| p.descendants().filter(|n| n.has_tag_name("Price")))
            .find(|n| n.attribute("Duration") == Some("1"))
            .and_then(|n| {
                let value = n
                    .attribute("YourPrice")
                    .filter(|v| !v.is_empty())
                    .or(n.attribute("Price"))?
                    .parse::<f64>()
                    .ok()?;
                Some((value, n.attribute("Currency").unwrap_or("USD").to_string()))
            });
        Ok(price)
    }

    async fn register(&self, name: &str, years: i32) -> AppResult<Registered> {
        if !self.sandbox && !self.allow_purchases {
            return Err(AppError::BadRequest(
                "live domain purchases are disabled; set REGISTRAR_ALLOW_PURCHASES=true to enable"
                    .into(),
            ));
        }
        let mut params: Vec<(String, String)> = vec![
            ("DomainName".into(), name.into()),
            ("Years".into(), years.to_string()),
        ];
        for role in ["Registrant", "Tech", "Admin", "AuxBilling"] {
            for (field, env) in CONTACT_FIELDS {
                let value = std::env::var(env)
                    .ok()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or_else(|| {
                        AppError::Internal(format!("registrant contact not configured: set {env}"))
                    })?;
                params.push((format!("{role}{field}"), value));
            }
        }

        let xml = self.call("namecheap.domains.create", params).await?;
        let doc =
            roxmltree::Document::parse(&xml).map_err(|e| AppError::Internal(e.to_string()))?;
        let ok = doc
            .descendants()
            .find(|n| n.has_tag_name("DomainCreateResult"))
            .and_then(|n| n.attribute("Registered"))
            == Some("true");
        if !ok {
            return Err(AppError::Internal(format!(
                "registrar did not register {name}"
            )));
        }
        Ok(Registered {
            expires_at: Utc::now().checked_add_months(Months::new(12 * years as u32)),
        })
    }

    async fn set_a_records(&self, name: &str, ip: &str) -> AppResult<()> {
        let (sld, tld) = split_sld_tld(name)?;
        let mut params: Vec<(String, String)> =
            vec![("SLD".into(), sld.into()), ("TLD".into(), tld.into())];
        for (i, host) in ["@", "www"].iter().enumerate() {
            let n = i + 1;
            params.push((format!("HostName{n}"), (*host).into()));
            params.push((format!("RecordType{n}"), "A".into()));
            params.push((format!("Address{n}"), ip.into()));
            params.push((format!("TTL{n}"), "1800".into()));
        }
        let xml = self.call("namecheap.domains.dns.setHosts", params).await?;
        let doc =
            roxmltree::Document::parse(&xml).map_err(|e| AppError::Internal(e.to_string()))?;
        let ok = doc
            .descendants()
            .find(|n| n.has_tag_name("DomainDNSSetHostsResult"))
            .and_then(|n| n.attribute("IsSuccess"))
            == Some("true");
        if ok {
            Ok(())
        } else {
            Err(AppError::Internal(format!(
                "registrar rejected DNS update for {name}"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_validation() {
        assert_eq!(normalize_domain(" Example.COM. ").unwrap(), "example.com");
        assert!(normalize_domain("my-site.localhost").is_ok());
        assert!(normalize_domain("a.co.uk").is_ok());
        for bad in [
            "localhost",
            "-a.com",
            "a-.com",
            "a..com",
            "a.c",
            "a.c0m",
            "a b.com",
            "a/b.com",
        ] {
            assert!(normalize_domain(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn sld_tld() {
        assert_eq!(
            split_sld_tld("example.co.uk").unwrap(),
            ("example", "co.uk")
        );
    }
}
