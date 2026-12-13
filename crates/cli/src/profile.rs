//! get-hired CLI - Profile ingestion and management module.
//!
//! Handles parsing profile data from JSON, TOML, or unstructured Markdown/text
//! resumes/notes (via an [`LlmProvider`]), building the atomic evidence bank,
//! optionally generating embeddings, and persisting everything to SQLite.

use anyhow::{Context, Result};
use std::path::Path;
use tracing::{info, warn};

use get_hired_core::profile::UserProfile;
use get_hired_llm::provider::{ChatMessage, CompletionRequest, EmbeddingRequest, LlmProvider};
use get_hired_store::repos::{AuditRepo, ProfileRepo};
use get_hired_store::Database;

/// Ingest a user profile from a JSON, TOML, Markdown, or plain-text file.
///
/// - `.json` and `.toml` files are parsed directly into [`UserProfile`].
/// - `.md` / `.txt` files (resumes, GitHub notes, project write-ups) are parsed
///   using `parsing_llm` if provided.
/// - If `embedding_llm` is provided, generates embeddings for each evidence entry
///   (falling back gracefully if the embedding provider fails or lacks an API key).
pub async fn ingest_profile(
    path: &str,
    db: &Database,
    parsing_llm: Option<&dyn LlmProvider>,
    embedding_llm: Option<&dyn LlmProvider>,
) -> Result<UserProfile> {
    let content = read_resume_text(path).await?;

    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("json")
        .to_lowercase();

    let mut profile: UserProfile = match ext.as_str() {
        "toml" => toml::from_str(&content).with_context(|| "Failed to parse TOML profile")?,
        "json" => serde_json::from_str(&content).with_context(|| "Failed to parse JSON profile")?,
        "md" | "txt" | "pdf" | "docx" => {
            let llm = parsing_llm.ok_or_else(|| {
                anyhow::anyhow!(
                    "Unstructured '.{}' ingestion requires an LLM provider (configure an API key or pass --faux)",
                    ext
                )
            })?;
            parse_unstructured_profile(&content, llm).await?
        }
        other => anyhow::bail!(
            "Unsupported profile extension '.{}'. Use .json, .toml, .md, .txt, .pdf, or .docx",
            other
        ),
    };

    info!(name = %profile.name, email = %profile.email, "Parsed user profile");

    anyhow::ensure!(
        !profile.name.trim().is_empty() && !profile.email.trim().is_empty(),
        "Profile requires name and email"
    );
    if matches!(ext.as_str(), "pdf" | "docx") {
        profile.resume_path = Some(std::fs::canonicalize(path)?.to_string_lossy().into_owned());
    }
    // Build atomic evidence bank from profile data
    profile.build_evidence_bank();

    // Optionally generate embeddings for every evidence entry
    if let Some(emb_provider) = embedding_llm {
        if !profile.evidence_bank.entries.is_empty() {
            let texts: Vec<String> = profile
                .evidence_bank
                .entries
                .iter()
                .map(|e| match &e.details {
                    Some(d) => format!("{} ({})", e.claim, d),
                    None => e.claim.clone(),
                })
                .collect();

            match emb_provider
                .embed(EmbeddingRequest { texts, model: None })
                .await
            {
                Ok(resp) => {
                    for (entry, vec) in profile
                        .evidence_bank
                        .entries
                        .iter_mut()
                        .zip(resp.embeddings)
                    {
                        entry.embedding = Some(vec);
                    }
                    info!(
                        count = profile.evidence_bank.entries.len(),
                        model = %resp.model,
                        "Generated embeddings for evidence bank"
                    );
                }
                Err(e) => {
                    warn!(
                        "Skipping evidence embeddings ({}): proceeding with keyword search only",
                        e
                    );
                }
            }
        }
    }

    if let Some(current) = ProfileRepo::load(db.pool()).await? {
        if current.email.eq_ignore_ascii_case(&profile.email) {
            profile.id = current.id;
            profile.created_at = current.created_at;
            if profile.resume_path.is_none() {
                profile.resume_path = current.resume_path;
            }
            let explicit = match ext.as_str() {
                "json" => serde_json::from_str::<serde_json::Value>(&content).ok(),
                "toml" => toml::from_str::<toml::Value>(&content)
                    .ok()
                    .and_then(|v| serde_json::to_value(v).ok()),
                _ => None,
            };
            if explicit
                .as_ref()
                .and_then(|v| v.get("preferences"))
                .is_none()
            {
                profile.preferences = current.preferences;
            }
            if explicit.as_ref().and_then(|v| v.get("rubric")).is_none() {
                profile.rubric = current.rubric;
            }
            if explicit
                .as_ref()
                .and_then(|v| v.get("safety_limits"))
                .is_none()
            {
                profile.safety_limits = current.safety_limits;
            }
        }
    }
    let evidence_count = profile.evidence_bank.entries.len();
    info!(evidence_count, "Built evidence bank from profile");

    // Persist profile + evidence bank + audit record
    ProfileRepo::save_with_evidence(db.pool(), &profile)
        .await
        .with_context(|| "Failed to save profile to database")?;

    let audit_data = serde_json::json!({
        "source_path": path,
        "name": profile.name,
        "evidence_count": evidence_count,
    });
    AuditRepo::log(db.pool(), "profile_ingested", None, Some(&audit_data)).await?;

    info!(
        evidence_count,
        "Persisted profile and evidence bank to database"
    );
    Ok(profile)
}

/// Extract text locally before the configured model parses the resume.
/// PDF uses Poppler's pdftotext; DOCX uses Python's standard-library ZIP/XML parser.
pub async fn read_resume_text(path: &str) -> Result<String> {
    let canonical = tokio::fs::canonicalize(path)
        .await
        .with_context(|| format!("Cannot open resume {path}"))?;
    anyhow::ensure!(
        tokio::fs::metadata(&canonical).await?.len() <= 2 * 1024 * 1024,
        "Resume exceeds 2 MiB limit"
    );
    let ext = canonical
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let mut command = match ext.as_str() {
        "pdf" => {
            let mut cmd = tokio::process::Command::new("pdftotext");
            cmd.args(["-layout", "-enc", "UTF-8"])
                .arg(&canonical)
                .arg("-");
            cmd
        }
        "docx" => {
            let mut cmd = tokio::process::Command::new("python3");
            cmd.arg("-c")
                .arg(
                    r#"import sys,zipfile,xml.etree.ElementTree as E
with zipfile.ZipFile(sys.argv[1]) as z:
    info=z.getinfo('word/document.xml')
    if info.file_size>4*1024*1024: raise ValueError('DOCX document exceeds 4 MiB extracted limit')
    root=E.fromstring(z.read(info))
    ns={'w':'http://schemas.openxmlformats.org/wordprocessingml/2006/main'}
    print('\n'.join(''.join(p.itertext()) for p in root.findall('.//w:p',ns)))
"#,
                )
                .arg(&canonical);
            cmd
        }
        _ => return Ok(tokio::fs::read_to_string(canonical).await?),
    };
    command.kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .context("Resume text extraction timed out")?
        .context("Resume extraction requires pdftotext (PDF) or python3 (DOCX)")?;
    anyhow::ensure!(
        output.status.success(),
        "Resume extraction failed: {}",
        String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(500)
            .collect::<String>()
    );
    anyhow::ensure!(
        output.stdout.len() <= 2 * 1024 * 1024,
        "Extracted resume exceeds 2 MiB limit"
    );
    let text = String::from_utf8(output.stdout).context("Extracted resume is not UTF-8")?;
    anyhow::ensure!(
        !text.trim().is_empty(),
        "Resume contains no extractable text; scanned PDFs require OCR before ingestion"
    );
    Ok(text)
}

/// Use an LLM provider to extract a structured [`UserProfile`] from raw resume / notes text.
pub async fn parse_unstructured_profile(text: &str, llm: &dyn LlmProvider) -> Result<UserProfile> {
    let system_prompt = r#"You extract structured candidate profile JSON from raw resumes, GitHub bios, and project notes.
Return ONLY valid JSON with these fields (omit unknown optional fields):
{
  "name": "string",
  "email": "string (use 'unknown@example.com' if missing)",
  "phone": "optional string",
  "location": "optional string",
  "headline": "optional string",
  "summary": "optional string",
  "github": "optional string",
  "linkedin": "optional string",
  "twitter": "optional string",
  "website": "optional string",
  "skills": ["string"],
  "experiences": [{"title": "string", "company": "string", "start_date": "optional", "end_date": "optional", "description": "optional", "highlights": ["string"]}],
  "education": [{"institution": "string", "degree": "string", "field": "string"}],
  "projects": [{"name": "string", "description": "optional", "url": "optional", "repo": "optional", "tech_stack": ["string"], "highlights": ["string"]}]
}
Do not invent facts not present in the input text."#;

    let req = CompletionRequest::new(vec![
        ChatMessage::system(system_prompt),
        ChatMessage::user(text),
    ])
    .with_temperature(0.1);

    let resp = llm
        .complete(req)
        .await
        .context("The drafting model could not extract the resume")?;
    anyhow::ensure!(
        resp.finish_reason.as_deref() != Some("length"),
        "The drafting model ran out of output tokens while extracting the resume. Increase drafting_llm.max_tokens or choose another model."
    );
    let cleaned = strip_markdown_json_fences(&resp.content);
    let profile: UserProfile = serde_json::from_str(&cleaned).context(
        "The drafting model returned invalid profile JSON. Retry or choose another model.",
    )?;
    Ok(profile)
}

fn strip_markdown_json_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(after_start) = trimmed.strip_prefix("```json") {
        if let Some(inner) = after_start.strip_suffix("```") {
            return inner.trim().to_string();
        }
    }
    if let Some(after_start) = trimmed.strip_prefix("```") {
        if let Some(inner) = after_start.strip_suffix("```") {
            return inner.trim().to_string();
        }
    }
    trimmed.to_string()
}

/// Create a sample profile template file.
pub fn generate_sample_profile() -> String {
    let sample = serde_json::json!({
        "name": "Your Name",
        "email": "you@example.com",
        "phone": "+1-234-567-8900",
        "location": "San Francisco, CA",
        "headline": "Full-Stack Engineer | Rust & TypeScript",
        "summary": "Passionate engineer with 5 years of experience building scalable systems.",
        "github": "https://github.com/yourusername",
        "linkedin": "https://linkedin.com/in/yourusername",
        "twitter": "https://twitter.com/yourusername",
        "website": "https://yoursite.dev",
        "skills": [
            "Rust", "TypeScript", "Python", "PostgreSQL", "Redis",
            "Docker", "Kubernetes", "AWS", "React", "Node.js"
        ],
        "experiences": [
            {
                "title": "Senior Software Engineer",
                "company": "TechCorp",
                "start_date": "2022-01",
                "end_date": null,
                "description": "Led backend architecture for real-time data pipeline processing 10M events/day",
                "highlights": [
                    "Reduced p99 latency by 60% through architectural redesign",
                    "Mentored team of 4 junior engineers"
                ]
            },
            {
                "title": "Software Engineer",
                "company": "StartupCo",
                "start_date": "2020-03",
                "end_date": "2022-01",
                "description": "Built core product features for B2B SaaS platform",
                "highlights": [
                    "Implemented real-time collaboration features",
                    "Grew user base from 1K to 50K MAU"
                ]
            }
        ],
        "education": [
            {
                "institution": "MIT",
                "degree": "BS",
                "field": "Computer Science",
                "start_date": "2016-09",
                "end_date": "2020-05",
                "gpa": "3.8"
            }
        ],
        "projects": [
            {
                "name": "distributed-cache",
                "description": "High-performance distributed cache in Rust with consistent hashing",
                "url": "https://github.com/you/distributed-cache",
                "repo": "https://github.com/you/distributed-cache",
                "tech_stack": ["Rust", "tokio", "gRPC"],
                "highlights": [
                    "10x faster than Redis for specific workloads",
                    "200+ GitHub stars"
                ]
            }
        ],
        "preferences": {
            "roles": ["Backend Engineer", "Full-Stack Engineer", "Systems Engineer"],
            "locations": ["San Francisco", "New York", "Remote"],
            "remote_only": false,
            "min_company_size": null,
            "max_company_size": 200,
            "preferred_stages": ["Seed", "Series A", "Series B"],
            "excluded_companies": [],
            "interests": ["developer tools", "infrastructure", "AI/ML", "fintech"]
        }
    });

    serde_json::to_string_pretty(&sample).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_llm::faux::FauxProvider;

    #[tokio::test]
    async fn test_ingest_sample_json_profile_with_faux_embeddings() {
        let db = Database::in_memory().await.unwrap();
        let dir = std::env::temp_dir().join(format!("get_hired_prof_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("profile.json");
        std::fs::write(&file, generate_sample_profile()).unwrap();

        let faux = FauxProvider::new();
        let profile = ingest_profile(file.to_str().unwrap(), &db, None, Some(&faux))
            .await
            .unwrap();

        assert_eq!(profile.name, "Your Name");
        assert!(!profile.evidence_bank.entries.is_empty());
        assert!(profile.evidence_bank.entries[0].embedding.is_some());

        let reloaded = ProfileRepo::load(db.pool()).await.unwrap().unwrap();
        assert_eq!(reloaded.name, "Your Name");
        assert_eq!(
            reloaded.evidence_bank.entries.len(),
            profile.evidence_bank.entries.len()
        );
        assert!(reloaded.evidence_bank.entries[0].embedding.is_some());

        let audits = AuditRepo::by_kind(db.pool(), "profile_ingested")
            .await
            .unwrap();
        assert_eq!(audits.len(), 1);

        let _ = std::fs::remove_dir_all(dir);
        db.close().await;
    }

    #[tokio::test]
    async fn test_ingest_markdown_resume_with_faux_llm() {
        let db = Database::in_memory().await.unwrap();
        let dir = std::env::temp_dir().join(format!("get_hired_md_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("resume.md");
        std::fs::write(&file, "# Grace Hopper\nBuilt first compiler.").unwrap();

        let faux = FauxProvider::new();
        faux.queue_response(
            r#"```json
{
  "name": "Grace Hopper",
  "email": "grace@compiler.org",
  "skills": ["COBOL", "Compilers"],
  "projects": [{"name": "FLOW-MATIC", "description": "First English-like data processing language", "highlights": ["Pioneered machine-independent compilers"]}]
}
```"#,
        );

        let profile = ingest_profile(file.to_str().unwrap(), &db, Some(&faux), Some(&faux))
            .await
            .unwrap();
        assert_eq!(profile.name, "Grace Hopper");
        assert_eq!(profile.evidence_bank.entries.len(), 4); // 2 skills + 1 project + 1 highlight

        let _ = std::fs::remove_dir_all(dir);
        db.close().await;
    }
}

#[cfg(test)]
mod document_tests {
    use super::*;
    #[tokio::test]
    async fn docx_text_is_extracted_locally_with_paragraphs() {
        let path = std::env::temp_dir().join(format!("resume-{}.docx", uuid::Uuid::new_v4()));
        let result=tokio::process::Command::new("python3").arg("-c").arg(r#"import sys,zipfile
with zipfile.ZipFile(sys.argv[1],'w') as z:
    z.writestr('word/document.xml','<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Ada &amp; Rust</w:t></w:r></w:p><w:p><w:r><w:t>Backend projects</w:t></w:r></w:p></w:body></w:document>')
"#).arg(&path).status().await.unwrap();
        assert!(result.success());
        assert_eq!(
            read_resume_text(path.to_str().unwrap())
                .await
                .unwrap()
                .trim(),
            "Ada & Rust\nBackend projects"
        );
        tokio::fs::remove_file(path).await.unwrap();
    }
}

#[cfg(test)]
mod resume_policy_tests {
    use super::*;
    use get_hired_llm::faux::FauxProvider;
    #[tokio::test]
    async fn resume_updates_preserve_existing_user_preferences_safety_and_upload() {
        let db = Database::in_memory().await.unwrap();
        let mut original = UserProfile::new("Ada", "ada@example.com");
        original.preferences.roles = vec!["Systems Engineer".into()];
        original.safety_limits.daily_email_cap = 1;
        original.rubric.required_skills = vec!["Rust".into()];
        original.resume_path = Some("/existing/resume.pdf".into());
        original.build_evidence_bank();
        ProfileRepo::save_with_evidence(db.pool(), &original)
            .await
            .unwrap();
        let path = std::env::temp_dir().join(format!(
            "get-hired-resume-policy-{}.md",
            uuid::Uuid::new_v4()
        ));
        std::fs::write(&path, "Ada, ada@example.com, Go developer").unwrap();
        let faux = FauxProvider::new();
        faux.queue_response(r#"{"name":"Ada","email":"ada@example.com","skills":["Go"]}"#);
        let next = ingest_profile(path.to_str().unwrap(), &db, Some(&faux), None)
            .await
            .unwrap();
        assert_eq!(next.id, original.id);
        assert_eq!(next.resume_path, original.resume_path);
        assert_eq!(next.preferences.roles, original.preferences.roles);
        assert_eq!(next.safety_limits.daily_email_cap, 1);
        assert_eq!(next.rubric.required_skills, vec!["Rust"]);
        assert_eq!(next.skills, vec!["Go"]);
        std::fs::remove_file(path).unwrap();
        db.close().await;
    }
}
