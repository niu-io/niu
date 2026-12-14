use ring::{
    aead, hmac,
    rand::{SecureRandom, SystemRandom},
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Encryption material is supplied by the deployment, never the database.
/// Do not derive Debug or Serialize for this type.
#[derive(Clone)]
pub struct CredentialCipher {
    aead: std::sync::Arc<aead::LessSafeKey>,
    equality: std::sync::Arc<hmac::Key>,
}

impl CredentialCipher {
    pub fn new(master_secret: &str) -> Result<Self, &'static str> {
        if master_secret.len() < 32
            || master_secret.trim() != master_secret
            || master_secret.starts_with("replace-")
            || master_secret.chars().any(char::is_control)
        {
            return Err(
                "NIU_VENDOR_ENCRYPTION_KEY must be a high-entropy secret of at least 32 characters",
            );
        }
        let key = Sha256::digest(master_secret.as_bytes());
        let unbound = aead::UnboundKey::new(&aead::AES_256_GCM, &key)
            .map_err(|_| "vendor encryption is unavailable")?;
        let mut eq_hasher = Sha256::new();
        eq_hasher.update(b"niu.vendor-credential-equality-key.v1\0");
        eq_hasher.update(master_secret.as_bytes());
        let eq_bytes = eq_hasher.finalize();
        Ok(Self {
            aead: std::sync::Arc::new(aead::LessSafeKey::new(unbound)),
            equality: std::sync::Arc::new(hmac::Key::new(hmac::HMAC_SHA256, &eq_bytes)),
        })
    }

    /// Normalize a user-pasted provider API key before equality check, sealing,
    /// or upstream verification. Rejects empty, oversized, or control-char inputs.
    pub fn normalize_api_key(raw: &str) -> Result<&str, &'static str> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 8192 || trimmed.chars().any(char::is_control) {
            return Err("invalid provider credential");
        }
        Ok(trimmed)
    }

    /// Safe masked hint returned only to authorized administrators.
    /// Protects short secrets: keys shorter than 8 characters return `None`;
    /// 8–11 characters reveal only the last 2 characters; 12+ characters reveal
    /// the last 4 characters. Never returns the full credential or equality token.
    pub fn safe_credential_hint(normalized_secret: &str) -> Option<String> {
        let chars: Vec<char> = normalized_secret.chars().collect();
        let len = chars.len();
        if len >= 12 {
            let tail: String = chars[len - 4..].iter().collect();
            Some(format!("•••• {tail}"))
        } else if len >= 8 {
            let tail: String = chars[len - 2..].iter().collect();
            Some(format!("•••• {tail}"))
        } else {
            None
        }
    }

    /// Normalize an endpoint URL for scoped duplicate detection and AAD binding.
    pub fn canonical_endpoint(api_base: &str) -> String {
        let trimmed = api_base.trim().trim_end_matches('/');
        match url::Url::parse(trimmed) {
            Ok(parsed) => parsed.as_str().trim_end_matches('/').to_owned(),
            Err(_) => trimmed.to_ascii_lowercase(),
        }
    }

    /// Compute a 32-byte server-side protected HMAC-SHA256 equality token for
    /// duplicate detection, strictly scoped to owner/access-scope and effective
    /// endpoint (adapter-independent and stable before/after provider-row
    /// creation so concurrent connects, replacements, and legacy endpoints
    /// share the exact same equality key while never leaking across tenants,
    /// owners, or endpoints).
    /// Never serialize or return this value in API responses.
    pub fn credential_equality_token(
        &self,
        access_scope: niu_storage::VendorAccessScope,
        personal_owner: Option<Uuid>,
        api_base: &str,
        normalized_secret: &str,
    ) -> Vec<u8> {
        let mut ctx = hmac::Context::with_key(&self.equality);
        let push = |c: &mut hmac::Context, bytes: &[u8]| {
            c.update(&(bytes.len() as u64).to_be_bytes());
            c.update(bytes);
        };
        push(&mut ctx, b"niu.vendor-credential-equality.v1");
        push(&mut ctx, access_scope.as_str().as_bytes());
        match &personal_owner {
            Some(id) => push(&mut ctx, id.as_bytes().as_slice()),
            None => push(&mut ctx, &[]),
        }
        let endpoint = Self::canonical_endpoint(api_base);
        push(&mut ctx, endpoint.as_bytes());
        push(&mut ctx, normalized_secret.as_bytes());
        ctx.sign().as_ref().to_vec()
    }

    fn connect_job_candidate_aad(
        job_id: Uuid,
        access_scope: niu_storage::VendorAccessScope,
        personal_owner: Option<Uuid>,
        preset_id: &str,
        api_base: &str,
    ) -> Result<Vec<u8>, &'static str> {
        let preset = preset_id.trim();
        let endpoint = Self::canonical_endpoint(api_base);
        if preset.is_empty()
            || preset.len() > 64
            || preset.chars().any(char::is_control)
            || endpoint.is_empty()
            || endpoint.len() > 2048
        {
            return Err("invalid connect candidate binding");
        }
        let mut aad = b"niu.provider-credential-connect-candidate.v1".to_vec();
        aad.extend_from_slice(job_id.as_bytes());
        let scope = access_scope.as_str().as_bytes();
        aad.extend_from_slice(&(scope.len() as u32).to_be_bytes());
        aad.extend_from_slice(scope);
        match &personal_owner {
            Some(id) => {
                aad.push(1);
                aad.extend_from_slice(id.as_bytes());
            }
            None => aad.push(0),
        }
        aad.extend_from_slice(&(preset.len() as u32).to_be_bytes());
        aad.extend_from_slice(preset.as_bytes());
        aad.extend_from_slice(&(endpoint.len() as u32).to_be_bytes());
        aad.extend_from_slice(endpoint.as_bytes());
        Ok(aad)
    }

    /// Seal a confirmed first-time connect candidate bound strictly to
    /// `(job_id, access_scope, personal_owner, preset_id, canonical_endpoint)`
    /// so process crashes/restarts resume verification without plaintext on
    /// disk or orphan vendor records.
    pub fn seal_connect_job_candidate(
        &self,
        job_id: Uuid,
        access_scope: niu_storage::VendorAccessScope,
        personal_owner: Option<Uuid>,
        preset_id: &str,
        api_base: &str,
        normalized_secret: &str,
    ) -> Result<Vec<u8>, &'static str> {
        let normalized = Self::normalize_api_key(normalized_secret)?;
        let aad = Self::connect_job_candidate_aad(
            job_id,
            access_scope,
            personal_owner,
            preset_id,
            api_base,
        )?;
        self.seal_with_aad(&aad, normalized)
    }

    /// Open a confirmed first-time connect candidate only when the exact job,
    /// owner scope, preset, and endpoint binding match.
    pub fn open_connect_job_candidate(
        &self,
        job_id: Uuid,
        access_scope: niu_storage::VendorAccessScope,
        personal_owner: Option<Uuid>,
        preset_id: &str,
        api_base: &str,
        ciphertext: &[u8],
    ) -> Result<String, &'static str> {
        let aad = Self::connect_job_candidate_aad(
            job_id,
            access_scope,
            personal_owner,
            preset_id,
            api_base,
        )?;
        self.open_with_aad(&aad, ciphertext)
    }

    fn job_candidate_aad(
        job_id: Uuid,
        vendor_id: Uuid,
        expected_revision: i64,
    ) -> Result<Vec<u8>, &'static str> {
        if expected_revision < 1 {
            return Err("invalid candidate revision binding");
        }
        let mut aad = b"niu.provider-credential-job-candidate.v1".to_vec();
        aad.extend_from_slice(job_id.as_bytes());
        aad.extend_from_slice(vendor_id.as_bytes());
        aad.extend_from_slice(&expected_revision.to_be_bytes());
        Ok(aad)
    }

    /// Seal a replacement candidate credential bound strictly to one job,
    /// vendor, and expected vendor revision so transient retries can resume
    /// safely across restarts without overwriting live traffic or newer edits.
    pub fn seal_job_candidate(
        &self,
        job_id: Uuid,
        vendor_id: Uuid,
        expected_revision: i64,
        normalized_secret: &str,
    ) -> Result<Vec<u8>, &'static str> {
        let normalized = Self::normalize_api_key(normalized_secret)?;
        let aad = Self::job_candidate_aad(job_id, vendor_id, expected_revision)?;
        self.seal_with_aad(&aad, normalized)
    }

    /// Open a replacement candidate credential only when job, vendor, and
    /// expected vendor revision match exactly.
    pub fn open_job_candidate(
        &self,
        job_id: Uuid,
        vendor_id: Uuid,
        expected_revision: i64,
        ciphertext: &[u8],
    ) -> Result<String, &'static str> {
        let aad = Self::job_candidate_aad(job_id, vendor_id, expected_revision)?;
        self.open_with_aad(&aad, ciphertext)
    }

    /// Separate domain and exact revision/project binding from inference keys.
    pub fn seal_asset_management(
        &self,
        vendor: Uuid,
        revision: i64,
        project: &str,
        access_key: &str,
        secret_key: &str,
    ) -> Result<Vec<u8>, &'static str> {
        niu_media::asset_signing::AssetManagementSigner::new(access_key.into(), secret_key.into())
            .map_err(|_| "invalid asset management credentials")?;
        let aad = Self::asset_management_aad(vendor, revision, project)?;
        let record = serde_json::json!({"access_key":access_key,"secret_key":secret_key});
        let record =
            serde_json::to_string(&record).map_err(|_| "asset credential encryption failed")?;
        let ciphertext = self.seal_with_aad(&aad, &record)?;
        self.open_asset_management(vendor, revision, project, &ciphertext)?;
        Ok(ciphertext)
    }

    /// Decode only the exact management domain and binding into a non-debuggable
    /// signer. No inference-key fallback and no plaintext credential response.
    pub fn open_asset_management(
        &self,
        vendor: Uuid,
        revision: i64,
        project: &str,
        ciphertext: &[u8],
    ) -> Result<niu_media::asset_signing::AssetManagementSigner, &'static str> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Record {
            access_key: String,
            secret_key: String,
        }
        let aad = Self::asset_management_aad(vendor, revision, project)?;
        let plaintext = self
            .open_with_aad(&aad, ciphertext)
            .map_err(|_| "asset credential decoding failed")?;
        let record: Record =
            serde_json::from_str(&plaintext).map_err(|_| "asset credential decoding failed")?;
        niu_media::asset_signing::AssetManagementSigner::new(record.access_key, record.secret_key)
            .map_err(|_| "asset credential decoding failed")
    }

    pub(crate) fn asset_management_aad(
        vendor: Uuid,
        revision: i64,
        project: &str,
    ) -> Result<Vec<u8>, &'static str> {
        if revision <= 0
            || project.is_empty()
            || project.trim() != project
            || project.chars().count() > 1024
            || project.chars().any(char::is_control)
        {
            return Err("invalid asset management binding");
        }
        let mut aad = b"niu.asset-management-credentials.v1".to_vec();
        aad.extend_from_slice(vendor.as_bytes());
        aad.extend_from_slice(&revision.to_be_bytes());
        aad.extend_from_slice(project.as_bytes());
        Ok(aad)
    }

    #[cfg(test)]
    pub(crate) fn open_asset_management_fixture(
        &self,
        vendor: Uuid,
        revision: i64,
        project: &str,
        ciphertext: &[u8],
    ) -> Result<serde_json::Value, &'static str> {
        let aad = Self::asset_management_aad(vendor, revision, project)?;
        let value = self.open_with_aad(&aad, ciphertext)?;
        serde_json::from_str(&value).map_err(|_| "asset credential decoding failed")
    }

    pub(crate) fn seal_payment_configuration(&self, value: &str) -> Result<Vec<u8>, &'static str> {
        if value.len() > 16384 {
            return Err("Payment configuration is too large");
        }
        self.seal_with_aad(b"niu.payment-configuration.epay.v1", value)
    }
    pub(crate) fn open_payment_configuration(&self, value: &[u8]) -> Result<String, &'static str> {
        self.open_with_aad(b"niu.payment-configuration.epay.v1", value)
    }

    pub(crate) fn seal_event_subscription(
        &self,
        scope: niu_storage::TenantScope,
        id: Uuid,
        value: &str,
    ) -> Result<Vec<u8>, &'static str> {
        self.seal_with_aad(&Self::event_subscription_aad(scope, id), value)
    }
    pub(crate) fn open_event_subscription(
        &self,
        scope: niu_storage::TenantScope,
        id: Uuid,
        value: &[u8],
    ) -> Result<String, &'static str> {
        self.open_with_aad(&Self::event_subscription_aad(scope, id), value)
    }
    pub(crate) fn event_subscription_aad(scope: niu_storage::TenantScope, id: Uuid) -> Vec<u8> {
        let mut aad = b"niu.workspace-event-signing.v1".to_vec();
        aad.extend_from_slice(scope.organization_id.as_bytes());
        aad.extend_from_slice(scope.project_id.as_bytes());
        aad.extend_from_slice(id.as_bytes());
        aad
    }

    pub(crate) fn api_key_secret_aad(scope: niu_storage::TenantScope, id: Uuid) -> Vec<u8> {
        let mut aad = b"niu.api-key-secret.v1".to_vec();
        aad.extend_from_slice(scope.organization_id.as_bytes());
        aad.extend_from_slice(scope.project_id.as_bytes());
        aad.extend_from_slice(id.as_bytes());
        aad
    }

    pub(crate) fn seal_api_key_secret(
        &self,
        scope: niu_storage::TenantScope,
        id: Uuid,
        token: &str,
    ) -> Result<Vec<u8>, &'static str> {
        if token.len() != 68 || !token.starts_with("niu_") {
            return Err("invalid api key secret");
        }
        self.seal_with_aad(&Self::api_key_secret_aad(scope, id), token)
    }

    pub(crate) fn open_api_key_secret(
        &self,
        scope: niu_storage::TenantScope,
        id: Uuid,
        ciphertext: &[u8],
    ) -> Result<String, &'static str> {
        self.open_with_aad(&Self::api_key_secret_aad(scope, id), ciphertext)
    }

    pub fn seal(&self, vendor: Uuid, credential: &str) -> Result<Vec<u8>, &'static str> {
        self.seal_bounded(vendor, credential, 8192)
    }

    pub(crate) fn seal_asset_listing_result(
        &self,
        scope: niu_storage::TenantScope,
        listing: Uuid,
        value: &str,
    ) -> Result<Vec<u8>, &'static str> {
        if value.is_empty() || value.len() > 128000 {
            return Err("asset listing encryption failed");
        }
        self.seal_with_aad(&Self::asset_listing_aad(scope, listing), value)
    }
    pub(crate) fn open_asset_listing_result(
        &self,
        scope: niu_storage::TenantScope,
        listing: Uuid,
        value: &[u8],
    ) -> Result<String, &'static str> {
        if !(30..=131072).contains(&value.len()) {
            return Err("asset listing decoding failed");
        }
        self.open_with_aad(&Self::asset_listing_aad(scope, listing), value)
            .map_err(|_| "asset listing decoding failed")
    }
    fn asset_listing_aad(scope: niu_storage::TenantScope, listing: Uuid) -> Vec<u8> {
        let mut aad = b"niu.asset-listing-result.v1".to_vec();
        aad.extend_from_slice(scope.organization_id.as_bytes());
        aad.extend_from_slice(scope.project_id.as_bytes());
        aad.extend_from_slice(listing.as_bytes());
        aad
    }
    pub(crate) fn seal_asset_lookup_result(
        &self,
        scope: niu_storage::TenantScope,
        lookup: Uuid,
        value: &str,
    ) -> Result<Vec<u8>, &'static str> {
        if value.is_empty() || value.len() > 128000 {
            return Err("asset lookup encryption failed");
        }
        self.seal_with_aad(&Self::asset_lookup_aad(scope, lookup), value)
    }
    pub(crate) fn open_asset_lookup_result(
        &self,
        scope: niu_storage::TenantScope,
        lookup: Uuid,
        value: &[u8],
    ) -> Result<String, &'static str> {
        if !(30..=131072).contains(&value.len()) {
            return Err("asset lookup decoding failed");
        }
        self.open_with_aad(&Self::asset_lookup_aad(scope, lookup), value)
            .map_err(|_| "asset lookup decoding failed")
    }
    fn asset_lookup_aad(scope: niu_storage::TenantScope, lookup: Uuid) -> Vec<u8> {
        let mut aad = b"niu.asset-lookup-result.v1".to_vec();
        aad.extend_from_slice(scope.organization_id.as_bytes());
        aad.extend_from_slice(scope.project_id.as_bytes());
        aad.extend_from_slice(lookup.as_bytes());
        aad
    }

    pub(crate) fn seal_asset_update_patch(
        &self,
        scope: niu_storage::TenantScope,
        update: Uuid,
        value: &str,
    ) -> Result<Vec<u8>, &'static str> {
        if value.is_empty() || value.len() > 8000 {
            return Err("asset update encryption failed");
        }
        let encrypted = self.seal_with_aad(&Self::asset_update_aad(scope, update), value)?;
        self.open_asset_update_patch(scope, update, &encrypted)?;
        Ok(encrypted)
    }
    pub(crate) fn open_asset_update_patch(
        &self,
        scope: niu_storage::TenantScope,
        update: Uuid,
        value: &[u8],
    ) -> Result<String, &'static str> {
        if !(30..=8192).contains(&value.len()) {
            return Err("asset update decoding failed");
        }
        self.open_with_aad(&Self::asset_update_aad(scope, update), value)
            .map_err(|_| "asset update decoding failed")
    }
    fn asset_update_aad(scope: niu_storage::TenantScope, update: Uuid) -> Vec<u8> {
        let mut aad = b"niu.asset-group-update-patch.v1".to_vec();
        aad.extend_from_slice(scope.organization_id.as_bytes());
        aad.extend_from_slice(scope.project_id.as_bytes());
        aad.extend_from_slice(update.as_bytes());
        aad
    }

    pub(crate) fn seal_asset_read_result(
        &self,
        scope: niu_storage::TenantScope,
        read: Uuid,
        value: &str,
    ) -> Result<Vec<u8>, &'static str> {
        if value.is_empty() || value.len() > 8000 {
            return Err("asset read result encryption failed");
        }
        self.seal_with_aad(&Self::asset_read_aad(scope, read), value)
    }
    pub(crate) fn open_asset_read_result(
        &self,
        scope: niu_storage::TenantScope,
        read: Uuid,
        value: &[u8],
    ) -> Result<String, &'static str> {
        self.open_with_aad(&Self::asset_read_aad(scope, read), value)
            .map_err(|_| "asset read result decoding failed")
    }
    fn asset_read_aad(scope: niu_storage::TenantScope, read: Uuid) -> Vec<u8> {
        let mut aad = b"niu.asset-read-result.v1".to_vec();
        aad.extend_from_slice(scope.organization_id.as_bytes());
        aad.extend_from_slice(scope.project_id.as_bytes());
        aad.extend_from_slice(read.as_bytes());
        aad
    }

    pub(crate) fn seal_media_result(
        &self,
        scope: niu_storage::TenantScope,
        job: Uuid,
        kind: niu_storage::MediaResultKind,
        url: &str,
    ) -> Result<Vec<u8>, &'static str> {
        if url.is_empty()
            || url.len() > 8192
            || url.trim() != url
            || url.chars().any(char::is_control)
        {
            return Err("media result encryption failed");
        }
        self.seal_with_aad(&Self::media_aad(scope, job, kind), url)
    }
    pub fn open_media_result(
        &self,
        scope: niu_storage::TenantScope,
        job: Uuid,
        kind: niu_storage::MediaResultKind,
        value: &[u8],
    ) -> Result<String, &'static str> {
        self.open_with_aad(&Self::media_aad(scope, job, kind), value)
            .map_err(|_| "media result could not be decrypted")
    }
    pub(crate) fn seal_media_result_blob(
        &self,
        scope: niu_storage::TenantScope,
        job: Uuid,
        kind: niu_storage::MediaResultKind,
        bytes: &[u8],
    ) -> Result<Vec<u8>, &'static str> {
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        self.seal_with_aad(&Self::media_blob_aad(scope, job, kind), &encoded)
    }
    pub(crate) fn open_media_result_blob(
        &self,
        scope: niu_storage::TenantScope,
        job: Uuid,
        kind: niu_storage::MediaResultKind,
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, &'static str> {
        use base64::Engine;
        let encoded = self
            .open_with_aad(&Self::media_blob_aad(scope, job, kind), ciphertext)
            .map_err(|_| "media result copy could not be decrypted")?;
        base64::engine::general_purpose::STANDARD
            .decode(encoded.as_bytes())
            .map_err(|_| "media result copy could not be decrypted")
    }
    fn media_blob_aad(
        scope: niu_storage::TenantScope,
        job: Uuid,
        kind: niu_storage::MediaResultKind,
    ) -> Vec<u8> {
        let mut aad = b"niu.media-result-blob.v1".to_vec();
        aad.extend_from_slice(scope.organization_id.as_bytes());
        aad.extend_from_slice(scope.project_id.as_bytes());
        aad.extend_from_slice(job.as_bytes());
        aad.extend_from_slice(kind.as_str().as_bytes());
        aad
    }

    fn media_aad(
        scope: niu_storage::TenantScope,
        job: Uuid,
        kind: niu_storage::MediaResultKind,
    ) -> Vec<u8> {
        let mut aad = b"niu.media-result.v1".to_vec();
        aad.extend_from_slice(scope.organization_id.as_bytes());
        aad.extend_from_slice(scope.project_id.as_bytes());
        aad.extend_from_slice(job.as_bytes());
        aad.extend_from_slice(kind.as_str().as_bytes());
        aad
    }

    pub(crate) fn retained_content_aad(
        domain: niu_storage::EncryptedContentDomain,
        content: &niu_storage::EncryptedContent,
    ) -> Result<Vec<u8>, &'static str> {
        use niu_storage::EncryptedContentDomain as Domain;
        Ok(match domain {
            Domain::MediaResult => {
                let kind = match content.discriminator.as_str() {
                    "video" => niu_storage::MediaResultKind::Video,
                    "last_frame" => niu_storage::MediaResultKind::LastFrame,
                    _ => return Err("Invalid retained media result binding"),
                };
                Self::media_aad(content.scope, content.id, kind)
            }
            Domain::ProviderVerification => niu_storage::workspace_provider_verification_aad(
                content.scope,
                content
                    .key_id
                    .ok_or("Invalid retained Provider verification binding")?,
                content.id,
            ),
            Domain::WorkspaceAsset => {
                niu_storage::workspace_asset_content_aad(content.scope, content.id)
            }
            Domain::AssetListing => Self::asset_listing_aad(content.scope, content.id),
            Domain::AssetLookup => Self::asset_lookup_aad(content.scope, content.id),
            Domain::AssetRead => Self::asset_read_aad(content.scope, content.id),
            Domain::AssetPatch => Self::asset_update_aad(content.scope, content.id),
            Domain::InspectedImage => niu_storage::inspected_image_source_aad(
                content.scope,
                content.key_id.ok_or("Invalid retained image binding")?,
                content.id,
            ),
        })
    }

    /// A protected OAuth record contains several tokens, not a single API key.
    pub(crate) fn seal_oauth(&self, account: Uuid, record: &str) -> Result<Vec<u8>, &'static str> {
        self.seal_bounded(account, record, 64 * 1024)
    }

    fn seal_bounded(
        &self,
        vendor: Uuid,
        credential: &str,
        limit: usize,
    ) -> Result<Vec<u8>, &'static str> {
        if credential.is_empty()
            || credential.len() > limit
            || credential.chars().any(char::is_control)
            || credential.trim() != credential
        {
            return Err(
                "vendor credential must be nonempty and contain no whitespace padding or control characters",
            );
        }
        self.seal_with_aad(vendor.as_bytes(), credential)
    }

    fn seal_with_aad(&self, aad: &[u8], credential: &str) -> Result<Vec<u8>, &'static str> {
        self.seal_bytes_with_aad(aad, credential.as_bytes())
    }

    /// Binary content uses the same versioned authenticated envelope. Callers
    /// supply a domain-separated binding and enforce their own content bounds.
    pub(crate) fn seal_bytes_with_aad(
        &self,
        aad: &[u8],
        bytes: &[u8],
    ) -> Result<Vec<u8>, &'static str> {
        let mut nonce = [0_u8; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| "credential encryption failed")?;
        let tag_len = self.aead.algorithm().tag_len();
        let mut result = Vec::with_capacity(13 + bytes.len() + tag_len);
        result.push(1);
        result.extend_from_slice(&nonce);
        result.extend_from_slice(bytes);
        let tag = self
            .aead
            .seal_in_place_separate_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad),
                &mut result[13..],
            )
            .map_err(|_| "credential encryption failed")?;
        result.extend_from_slice(tag.as_ref());
        Ok(result)
    }

    pub fn open(&self, vendor: Uuid, value: &[u8]) -> Result<String, &'static str> {
        self.open_with_aad(vendor.as_bytes(), value)
    }

    fn open_with_aad(&self, aad: &[u8], value: &[u8]) -> Result<String, &'static str> {
        String::from_utf8(self.open_bytes_with_aad(aad, value)?)
            .map_err(|_| "vendor credential could not be decrypted")
    }

    /// Authentication must complete before any decrypted binary bytes escape.
    pub(crate) fn open_bytes_with_aad(
        &self,
        aad: &[u8],
        value: &[u8],
    ) -> Result<Vec<u8>, &'static str> {
        if value.len() < 30 || value[0] != 1 {
            return Err("vendor credential could not be decrypted");
        }
        let nonce: [u8; 12] = value[1..13]
            .try_into()
            .map_err(|_| "vendor credential could not be decrypted")?;
        let mut encrypted = value[13..].to_vec();
        let plaintext_len = self
            .aead
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad),
                &mut encrypted,
            )
            .map_err(|_| "vendor credential could not be decrypted")?
            .len();
        encrypted.truncate(plaintext_len);
        Ok(encrypted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_signing_credentials_are_bound_to_workspace_subscription_and_domain() {
        let cipher =
            CredentialCipher::new("event-signing-test-master-key-at-least-32-characters").unwrap();
        let scope = niu_storage::TenantScope {
            organization_id: Uuid::new_v4(),
            project_id: Uuid::new_v4(),
        };
        let id = Uuid::new_v4();
        let encrypted = cipher
            .seal_event_subscription(scope, id, "fixture-signing-secret")
            .unwrap();
        assert_eq!(
            cipher
                .open_event_subscription(scope, id, &encrypted)
                .unwrap(),
            "fixture-signing-secret"
        );
        assert!(
            cipher
                .open_event_subscription(
                    niu_storage::TenantScope {
                        project_id: Uuid::new_v4(),
                        ..scope
                    },
                    id,
                    &encrypted
                )
                .is_err()
        );
        assert!(
            cipher
                .open_event_subscription(
                    niu_storage::TenantScope {
                        organization_id: Uuid::new_v4(),
                        ..scope
                    },
                    id,
                    &encrypted
                )
                .is_err()
        );
        assert!(
            cipher
                .open_event_subscription(scope, Uuid::new_v4(), &encrypted)
                .is_err()
        );
        assert!(
            cipher.open(id, &encrypted).is_err(),
            "event signing ciphertext must not decode as a Provider credential"
        );
    }

    #[test]
    fn binary_source_envelope_is_randomized_and_scope_bound() {
        let cipher =
            CredentialCipher::new("a-test-only-master-key-with-at-least-32-characters").unwrap();
        let binding = |organization, workspace, key, source| {
            niu_storage::inspected_image_source_aad(
                niu_storage::TenantScope {
                    organization_id: organization,
                    project_id: workspace,
                },
                key,
                source,
            )
        };
        let organization = Uuid::new_v4();
        let workspace = Uuid::new_v4();
        let key = Uuid::new_v4();
        let source = Uuid::new_v4();
        let aad = binding(organization, workspace, key, source);
        let bytes = [0, 255, 128, 1, 0, 42, 250];
        let first = cipher.seal_bytes_with_aad(&aad, &bytes).unwrap();
        let second = cipher.seal_bytes_with_aad(&aad, &bytes).unwrap();
        assert_ne!(first, second);
        assert_eq!(cipher.open_bytes_with_aad(&aad, &first).unwrap(), bytes);
        assert!(cipher.open_with_aad(&aad, &first).is_err());
        for changed in [
            binding(Uuid::new_v4(), workspace, key, source),
            binding(organization, Uuid::new_v4(), key, source),
            binding(organization, workspace, Uuid::new_v4(), source),
            binding(organization, workspace, key, Uuid::new_v4()),
            b"niu.other-content.v1".to_vec(),
        ] {
            assert!(cipher.open_bytes_with_aad(&changed, &first).is_err());
        }
        let other =
            CredentialCipher::new("another-test-master-key-of-32-or-more-characters").unwrap();
        assert!(other.open_bytes_with_aad(&aad, &first).is_err());
        let mut tampered = first.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(cipher.open_bytes_with_aad(&aad, &tampered).is_err());
        for malformed in [&first[..12], &first[..first.len() - 1], &[2u8; 30][..]] {
            assert!(cipher.open_bytes_with_aad(&aad, malformed).is_err());
        }
    }

    #[test]
    fn asset_signer_decoding_rejects_conflicting_or_unexpected_records() {
        let cipher =
            CredentialCipher::new("a-test-only-master-key-with-at-least-32-characters").unwrap();
        let vendor = Uuid::new_v4();
        let aad = CredentialCipher::asset_management_aad(vendor, 1, "default").unwrap();
        let encrypted = cipher
            .seal_asset_management(vendor, 1, "default", "AKEXAMPLE", "fixture-secret")
            .unwrap();
        assert!(
            cipher
                .open_asset_management(vendor, 1, "default", &encrypted)
                .is_ok()
        );
        assert!(
            cipher
                .open_asset_management(vendor, 2, "default", &encrypted)
                .is_err()
        );
        assert!(
            cipher
                .open_asset_management(vendor, 1, "other", &encrypted)
                .is_err()
        );
        assert!(
            cipher
                .open_asset_management(Uuid::new_v4(), 1, "default", &encrypted)
                .is_err()
        );
        for record in [
            r#"{"access_key":"AKEXAMPLE","secret_key":"fixture","extra":true}"#,
            r#"{"access_key":"AKEXAMPLE","access_key":"OTHER","secret_key":"fixture"}"#,
            r#"{"access_key":"AKEXAMPLE","secret_key":""}"#,
            r#"{"access_key":null,"secret_key":"fixture"}"#,
        ] {
            let encrypted = cipher.seal_with_aad(&aad, record).unwrap();
            assert!(matches!(
                cipher.open_asset_management(vendor, 1, "default", &encrypted),
                Err("asset credential decoding failed")
            ));
        }
        let bearer = cipher.seal(vendor, "fixture-bearer").unwrap();
        assert!(
            cipher
                .open_asset_management(vendor, 1, "default", &bearer)
                .is_err()
        );
    }

    #[test]
    fn media_results_are_bound_to_tenant_job_kind_and_separate_from_credentials() {
        let cipher =
            CredentialCipher::new("a-test-only-master-key-with-at-least-32-characters").unwrap();
        let scope = niu_storage::TenantScope {
            organization_id: Uuid::new_v4(),
            project_id: Uuid::new_v4(),
        };
        let job = Uuid::new_v4();
        let kind = niu_storage::MediaResultKind::Video;
        let url = "https://media.example/video.mp4?signature=private";
        let encrypted = cipher.seal_media_result(scope, job, kind, url).unwrap();
        assert_eq!(
            cipher
                .open_media_result(scope, job, kind, &encrypted)
                .unwrap(),
            url
        );
        assert!(cipher.open(job, &encrypted).is_err());
        assert!(
            cipher
                .open_media_result(scope, Uuid::new_v4(), kind, &encrypted)
                .is_err()
        );
        assert!(
            cipher
                .open_media_result(
                    scope,
                    job,
                    niu_storage::MediaResultKind::LastFrame,
                    &encrypted
                )
                .is_err()
        );
        assert!(
            cipher
                .open_media_result(
                    niu_storage::TenantScope {
                        project_id: Uuid::new_v4(),
                        ..scope
                    },
                    job,
                    kind,
                    &encrypted
                )
                .is_err()
        );
        assert!(
            cipher
                .open_media_result(
                    niu_storage::TenantScope {
                        organization_id: Uuid::new_v4(),
                        ..scope
                    },
                    job,
                    kind,
                    &encrypted
                )
                .is_err()
        );
        assert!(
            !encrypted
                .windows(url.len())
                .any(|value| value == url.as_bytes())
        );
        let mut tampered = encrypted;
        *tampered.last_mut().unwrap() ^= 1;
        assert!(
            cipher
                .open_media_result(scope, job, kind, &tampered)
                .is_err()
        );
    }

    #[test]
    fn credentials_are_randomized_authenticated_and_bound_to_the_vendor() {
        let cipher =
            CredentialCipher::new("a-test-only-master-key-with-at-least-32-characters").unwrap();
        let id = Uuid::new_v4();
        let first = cipher.seal(id, "test-upstream-key").unwrap();
        let second = cipher.seal(id, "test-upstream-key").unwrap();
        assert_ne!(first, second);
        assert!(
            !first
                .windows(b"test-upstream-key".len())
                .any(|value| value == b"test-upstream-key")
        );
        assert_eq!(cipher.open(id, &first).unwrap(), "test-upstream-key");
        assert!(cipher.open(Uuid::new_v4(), &first).is_err());
        let wrong =
            CredentialCipher::new("another-test-master-key-of-32-or-more-characters").unwrap();
        assert!(wrong.open(id, &first).is_err());
        let mut tampered = first;
        *tampered.last_mut().unwrap() ^= 1;
        assert!(cipher.open(id, &tampered).is_err());
        assert!(cipher.open(id, &[1, 2]).is_err());
        assert!(CredentialCipher::new("short").is_err());
        assert!(cipher.seal(id, "key\n").is_err());
    }

    #[test]
    fn credential_hints_protect_short_keys_and_equality_tokens_are_strictly_scoped() {
        assert_eq!(CredentialCipher::safe_credential_hint("short"), None);
        assert_eq!(CredentialCipher::safe_credential_hint("1234567"), None);
        assert_eq!(
            CredentialCipher::safe_credential_hint("12345678"),
            Some("•••• 78".to_owned())
        );
        assert_eq!(
            CredentialCipher::safe_credential_hint("AIzaSyA12345678907K2P"),
            Some("•••• 7K2P".to_owned())
        );

        let cipher =
            CredentialCipher::new("a-test-only-master-key-with-at-least-32-characters").unwrap();
        let o1 = Uuid::new_v4();
        let o2 = Uuid::new_v4();
        let s1 = CredentialCipher::normalize_api_key("  sk-first-secret-7K2P  ").unwrap();
        let s2 = CredentialCipher::normalize_api_key("sk-second-secret-7K2P").unwrap();

        let tok1 = cipher.credential_equality_token(
            niu_storage::VendorAccessScope::Commercial,
            None,
            "https://generativelanguage.googleapis.com/v1beta/",
            s1,
        );
        let tok1_same = cipher.credential_equality_token(
            niu_storage::VendorAccessScope::Commercial,
            None,
            "https://GENERATIVELANGUAGE.googleapis.com:443/v1beta",
            "sk-first-secret-7K2P",
        );
        assert_eq!(tok1.len(), 32);
        assert_eq!(tok1, tok1_same);

        // Distinct secrets with identical last-4 suffix must NOT match.
        let tok2 = cipher.credential_equality_token(
            niu_storage::VendorAccessScope::Commercial,
            None,
            "https://generativelanguage.googleapis.com/v1beta",
            s2,
        );
        assert_ne!(tok1, tok2);

        // Same secret across different owners, access scopes, or endpoints must NOT match.
        let tok_personal_o1 = cipher.credential_equality_token(
            niu_storage::VendorAccessScope::Personal,
            Some(o1),
            "https://generativelanguage.googleapis.com/v1beta",
            s1,
        );
        let tok_personal_o2 = cipher.credential_equality_token(
            niu_storage::VendorAccessScope::Personal,
            Some(o2),
            "https://generativelanguage.googleapis.com/v1beta",
            s1,
        );
        let tok_internal_o1 = cipher.credential_equality_token(
            niu_storage::VendorAccessScope::Internal,
            Some(o1),
            "https://generativelanguage.googleapis.com/v1beta",
            s1,
        );
        let tok_other_endpoint = cipher.credential_equality_token(
            niu_storage::VendorAccessScope::Commercial,
            None,
            "https://custom.example.com/v1beta",
            s1,
        );
        assert_ne!(tok1, tok_personal_o1);
        assert_ne!(tok_personal_o1, tok_personal_o2);
        assert_ne!(tok_personal_o1, tok_internal_o1);
        assert_ne!(tok1, tok_other_endpoint);

        // First-time connect candidate encryption is bound strictly to
        // (job_id, access_scope, personal_owner, preset_id, canonical_endpoint).
        let connect_job = Uuid::new_v4();
        let sealed_connect = cipher
            .seal_connect_job_candidate(
                connect_job,
                niu_storage::VendorAccessScope::Commercial,
                None,
                "google",
                "https://generativelanguage.googleapis.com/v1beta/",
                s1,
            )
            .unwrap();
        assert!(
            !sealed_connect
                .windows(s1.len())
                .any(|value| value == s1.as_bytes())
        );
        assert_eq!(
            cipher
                .open_connect_job_candidate(
                    connect_job,
                    niu_storage::VendorAccessScope::Commercial,
                    None,
                    "google",
                    "https://GENERATIVELANGUAGE.googleapis.com/v1beta",
                    &sealed_connect
                )
                .unwrap(),
            s1
        );
        assert!(
            cipher
                .open_connect_job_candidate(
                    Uuid::new_v4(),
                    niu_storage::VendorAccessScope::Commercial,
                    None,
                    "google",
                    "https://generativelanguage.googleapis.com/v1beta",
                    &sealed_connect
                )
                .is_err()
        );
        assert!(
            cipher
                .open_connect_job_candidate(
                    connect_job,
                    niu_storage::VendorAccessScope::Personal,
                    Some(o1),
                    "google",
                    "https://generativelanguage.googleapis.com/v1beta",
                    &sealed_connect
                )
                .is_err()
        );
        assert!(
            cipher
                .open_connect_job_candidate(
                    connect_job,
                    niu_storage::VendorAccessScope::Commercial,
                    None,
                    "openai",
                    "https://generativelanguage.googleapis.com/v1beta",
                    &sealed_connect
                )
                .is_err()
        );
        assert!(
            cipher
                .open_connect_job_candidate(
                    connect_job,
                    niu_storage::VendorAccessScope::Commercial,
                    None,
                    "google",
                    "https://custom.example.com/v1beta",
                    &sealed_connect
                )
                .is_err()
        );
        assert!(cipher.open(connect_job, &sealed_connect).is_err());

        // Replace job candidate encryption is bound strictly to (job_id, vendor_id, expected_revision).
        let job_id = Uuid::new_v4();
        let vendor_id = Uuid::new_v4();
        let sealed = cipher.seal_job_candidate(job_id, vendor_id, 3, s1).unwrap();
        assert_eq!(
            cipher
                .open_job_candidate(job_id, vendor_id, 3, &sealed)
                .unwrap(),
            s1
        );
        assert!(
            cipher
                .open_job_candidate(job_id, vendor_id, 4, &sealed)
                .is_err()
        );
        assert!(
            cipher
                .open_job_candidate(Uuid::new_v4(), vendor_id, 3, &sealed)
                .is_err()
        );
        assert!(
            cipher
                .open_job_candidate(job_id, Uuid::new_v4(), 3, &sealed)
                .is_err()
        );
        assert!(cipher.open(vendor_id, &sealed).is_err());
        assert!(
            cipher
                .open_connect_job_candidate(
                    job_id,
                    niu_storage::VendorAccessScope::Commercial,
                    None,
                    "google",
                    "https://generativelanguage.googleapis.com/v1beta",
                    &sealed
                )
                .is_err()
        );
    }
}
