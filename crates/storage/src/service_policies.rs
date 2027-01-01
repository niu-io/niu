use crate::{OperatorAuditActor, Store, StoreError, is_valid_email_address};
use serde::{Deserialize, Serialize};

// A new edition of the built-in documents requires fresh approval. Never
// attribute changed contract text to an operator who approved an older one.
const EDITION: &str = "1.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServicePolicySettings {
    pub company_name_zh: String,
    pub company_name_en: String,
    pub address: String,
    pub email: String,
    pub privacy_url: String,
    pub terms_url: String,
    pub support_url: String,
}

impl Default for ServicePolicySettings {
    fn default() -> Self {
        Self {
            company_name_zh: "牛元公司".into(),
            company_name_en: "Niu Ltd.".into(),
            address: String::new(),
            email: String::new(),
            privacy_url: String::new(),
            terms_url: String::new(),
            support_url: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PolicyAction {
    Draft,
    Publish,
    Withdraw,
}

impl PolicyAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Publish => "publish",
            Self::Withdraw => "withdraw",
        }
    }
}

fn plain(value: &str, limit: usize) -> bool {
    value == value.trim()
        && value.chars().count() <= limit
        && !value.chars().any(|c| c.is_control()
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}' | '\u{feff}'))
}

fn public_link(value: &str) -> bool {
    value.is_empty()
        || (plain(value, 2048)
            && !value.contains(['\\', ' '])
            && value.starts_with("https://")
            && !value[8..].starts_with('/')
            && !value[8..]
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("")
                .contains('@')
            && url::Url::parse(value).is_ok_and(|url| {
                url.scheme() == "https"
                    && url.host().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
            }))
}

impl ServicePolicySettings {
    pub fn valid(&self, publish: bool) -> bool {
        [&self.company_name_en, &self.company_name_zh]
            .iter()
            .all(|s| !s.is_empty() && plain(s, 160))
            && plain(&self.address, 320)
            && (!publish || (!self.address.is_empty() && !self.email.is_empty()))
            && (self.email.is_empty()
                || (plain(&self.email, 254)
                    && is_valid_email_address(&self.email)
                    && self
                        .email
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
                    && self.email.split_once('@').is_some_and(|(local, host)| {
                        !local.starts_with('.')
                            && !local.ends_with('.')
                            && !local.contains("..")
                            && host.split('.').all(|label| {
                                !label.is_empty()
                                    && !label.starts_with('-')
                                    && !label.ends_with('-')
                                    && label
                                        .bytes()
                                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                            })
                    })))
            && [&self.privacy_url, &self.terms_url, &self.support_url]
                .iter()
                .all(|s| public_link(s))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ServicePolicies {
    pub revision: String,
    pub published_revision: Option<String>,
    pub updated_at: Option<String>,
    pub edition: &'static str,
    pub settings: ServicePolicySettings,
}

impl Default for ServicePolicies {
    fn default() -> Self {
        Self {
            revision: "0".into(),
            published_revision: None,
            updated_at: None,
            edition: EDITION,
            settings: ServicePolicySettings::default(),
        }
    }
}

impl Store {
    /// Filter drafts in SQL. A withdrawal or an obsolete edition suppresses
    /// older publications rather than silently restoring an earlier contract.
    pub async fn service_policies(&self, public: bool) -> Result<ServicePolicies, StoreError> {
        let row: Option<(i64, serde_json::Value, String, Option<i64>)> = sqlx::query_as(
            "WITH decision AS (
                SELECT CASE WHEN action = 'publish' AND edition = $2 THEN revision END AS live
                FROM service_policy_revisions WHERE action <> 'draft'
                ORDER BY revision DESC LIMIT 1
             )
             SELECT revision, settings,
                to_char(recorded_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"'),
                (SELECT live FROM decision)
             FROM service_policy_revisions
             WHERE NOT $1 OR revision = (SELECT live FROM decision)
             ORDER BY revision DESC LIMIT 1",
        )
        .bind(public)
        .bind(EDITION)
        .fetch_optional(&self.pool)
        .await?;
        let Some((revision, value, updated_at, published)) = row else {
            return Ok(ServicePolicies::default());
        };
        let settings: ServicePolicySettings =
            serde_json::from_value(value).map_err(|_| StoreError::InvalidObservation)?;
        if !settings.valid(public) {
            return Err(StoreError::InvalidObservation);
        }
        Ok(ServicePolicies {
            revision: revision.to_string(),
            published_revision: published.map(|v| v.to_string()),
            updated_at: Some(updated_at),
            edition: EDITION,
            settings,
        })
    }

    /// One append records both the decision and its audit actor. The unique
    /// revision arbitrates simultaneous writes based on the same snapshot.
    pub async fn save_service_policies(
        &self,
        expected: i64,
        edition: &str,
        action: PolicyAction,
        settings: &ServicePolicySettings,
        actor: OperatorAuditActor,
    ) -> Result<ServicePolicies, StoreError> {
        if edition != EDITION {
            return Err(StoreError::Conflict);
        }
        if !settings.valid(action == PolicyAction::Publish) {
            return Err(StoreError::InvalidObservation);
        }
        let next = expected
            .checked_add(1)
            .filter(|n| *n > 0)
            .ok_or(StoreError::Conflict)?;
        let (kind, actor_id) = actor.kind_and_id();
        let value = serde_json::to_value(settings).map_err(|_| StoreError::InvalidObservation)?;
        let (updated_at, previous): (String, Option<i64>) = sqlx::query_as(
            "INSERT INTO service_policy_revisions (revision, action, edition, settings, actor_kind, actor_id)
             SELECT $1, $2, $3, $4, $5, $6
             WHERE COALESCE((SELECT max(revision) FROM service_policy_revisions), 0) = $7
             ON CONFLICT DO NOTHING
             RETURNING to_char(recorded_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"'),
               (SELECT CASE WHEN action = 'publish' AND edition = $3 THEN revision END
                FROM service_policy_revisions WHERE action <> 'draft' ORDER BY revision DESC LIMIT 1)",
        ).bind(next).bind(action.as_str()).bind(EDITION).bind(value)
            .bind(kind).bind(actor_id).bind(expected)
            .fetch_optional(&self.pool).await?.ok_or(StoreError::Conflict)?;
        let published_revision = match action {
            PolicyAction::Publish => Some(next.to_string()),
            PolicyAction::Withdraw => None,
            PolicyAction::Draft => previous.map(|v| v.to_string()),
        };
        Ok(ServicePolicies {
            revision: next.to_string(),
            published_revision,
            updated_at: Some(updated_at),
            edition: EDITION,
            settings: settings.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edition_defaults_are_unpublished_and_require_operator_contact() {
        let snapshot = ServicePolicies::default();
        assert!(snapshot.published_revision.is_none());
        assert!(snapshot.settings.valid(false));
        assert!(!snapshot.settings.valid(true));
    }

    #[test]
    fn legal_links_must_be_public_https_without_credentials_or_ambiguous_characters() {
        assert!(public_link("https://docs.example.org/refunds?locale=zh"));
        for value in [
            "http://example.org",
            "javascript:alert(1)",
            "https://u:p@example.org",
            "https://@example.org",
            "https:///example.org",
            "https://one\\@two.org",
            "https://example.org\n",
            "https://example.org/\u{202e}xyz",
        ] {
            assert!(!public_link(value));
        }
    }
}
