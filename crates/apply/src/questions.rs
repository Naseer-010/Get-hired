//! Application question classification, AnswerBank lookup, and EvidenceBank-grounded answering.
//!
//! Ensures sensitive or unknown questions (work authorization, salary expectations,
//! visa sponsorship, demographics) pause and ask the user once on Telegram, then
//! persist into SQLite `answer_bank` so they are never asked twice.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use get_hired_core::profile::UserProfile;
use get_hired_core::types::{Dossier, Opportunity};
use get_hired_llm::provider::{ChatMessage, CompletionRequest, LlmProvider};
use get_hired_store::models::AnswerBankRow;

use crate::browser::{FillAction, FillKind, FormFieldSnapshot};

const SENSITIVE_KEYWORDS: &[&str] = &[
    "authorized to work",
    "work authorization",
    "legally authorized",
    "visa",
    "sponsorship",
    "sponsor",
    "salary",
    "compensation",
    "expected pay",
    "desired pay",
    "gender",
    "ethnicity",
    "race",
    "hispanic",
    "veteran",
    "disability",
    "pronouns",
    "sexual orientation",
    "date of birth",
    "citizenship",
    "security clearance",
    "criminal",
    "background check",
    "notice period",
    "start date",
    "relocate",
    "relocation",
];

/// A form question that must be answered by the user once and saved to `answer_bank`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissingQuestion {
    pub selector: String,
    pub question: String,
    pub is_sensitive: bool,
    pub options: Vec<String>,
}

/// Output of mapping [`FormFieldSnapshot`] entries against profile, answer bank, and LLM.
#[derive(Debug, Clone)]
pub struct FieldResolution {
    pub actions: Vec<FillAction>,
    pub filled_summary: Value,
    pub missing_questions: Vec<MissingQuestion>,
}

/// Detect whether a form question asks about sensitive/personal facts that must come from the user.
pub fn is_sensitive_question(label: &str) -> bool {
    let lower = label.to_lowercase();
    SENSITIVE_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// Map common candidate profile inputs deterministically without invoking the LLM.
pub fn match_standard_profile_field(
    field: &FormFieldSnapshot,
    profile: &UserProfile,
) -> Option<(FillKind, String)> {
    let hay = format!(
        "{} {}",
        field.label.to_lowercase(),
        field.name.as_deref().unwrap_or("").to_lowercase()
    );

    if is_sensitive_question(&hay) {
        return None;
    }
    if field.field_type == "file"
        && !(hay.contains("resume") || hay.split_whitespace().any(|s| s == "cv"))
    {
        // A cover letter or portfolio upload must never receive the resume by accident.
        return None;
    }
    if matches!(field.field_type.as_str(), "checkbox" | "radio") {
        return None;
    }
    if field.field_type == "file"
        || hay.contains("resume")
        || hay.split_whitespace().any(|s| s == "cv")
    {
        return profile
            .resume_path
            .as_deref()
            .filter(|p| !p.trim().is_empty() && std::path::Path::new(p).exists())
            .map(|p| (FillKind::File, p.to_string()));
    }

    let (first_name, last_name) = split_name(&profile.name);

    let val = if hay.contains("first name")
        || hay.contains("first_name")
        || hay.contains("firstname")
    {
        Some(first_name)
    } else if hay.contains("last name") || hay.contains("last_name") || hay.contains("lastname") {
        Some(last_name)
    } else if hay.contains("full name")
        || hay.trim() == "name"
        || hay.contains("_systemfield_name")
        || field.name.as_deref() == Some("name")
    {
        Some(profile.name.clone())
    } else if field.field_type == "email" || hay.contains("email") {
        Some(profile.email.clone())
    } else if hay.contains("phone") {
        profile.phone.clone()
    } else if hay.contains("linkedin") {
        profile.linkedin.clone()
    } else if hay.contains("github") {
        profile.github.clone()
    } else if hay.contains("twitter") || hay.contains("x.com") {
        profile.twitter.clone()
    } else if hay.contains("portfolio") || hay.contains("website") || hay.contains("personal url") {
        profile.website.clone()
    } else if hay.contains("location") || hay.contains("city") {
        profile.location.clone()
    } else if hay.contains("current company") || hay == "org" {
        profile.experiences.first().map(|e| e.company.clone())
    } else {
        None
    };

    val.filter(|s| !s.trim().is_empty())
        .map(|s| (kind_for_field(field), s))
}

fn split_name(full: &str) -> (String, String) {
    let parts: Vec<&str> = full.split_whitespace().collect();
    match parts.as_slice() {
        [] => ("".to_string(), "".to_string()),
        [single] => ((*single).to_string(), "".to_string()),
        [first, rest @ ..] => ((*first).to_string(), rest.join(" ")),
    }
}

fn kind_for_field(field: &FormFieldSnapshot) -> FillKind {
    match field.field_type.as_str() {
        "select" | "select-one" => FillKind::Select,
        "checkbox" => FillKind::Checkbox,
        "radio" => FillKind::Radio,
        "file" => FillKind::File,
        _ => FillKind::Text,
    }
}

/// Resolves form fields from Profile -> AnswerBank -> Evidence-grounded LLM,
/// collecting any sensitive or unknown required questions for Telegram confirmation.
pub async fn resolve_form_fields(
    fields: &[FormFieldSnapshot],
    profile: &UserProfile,
    saved_answers: &[AnswerBankRow],
    dossier: Option<&Dossier>,
    opp: &Opportunity,
    llm: &dyn LlmProvider,
) -> anyhow::Result<FieldResolution> {
    let mut actions = Vec::new();
    let mut summary = Map::new();
    let mut missing = Vec::new();

    for field in fields {
        if let Some((kind, value)) = match_standard_profile_field(field, profile) {
            summary.insert(field.label.clone(), Value::String(value.clone()));
            actions.push(FillAction {
                selector: field.selector.clone(),
                kind,
                value,
            });
            continue;
        }

        // Only explicit saved answers may select consent, personal facts, or uploads.
        if let Some(mut ans) = find_answer_in_bank(saved_answers, &field.label) {
            let kind = kind_for_field(field);
            if kind == FillKind::Radio {
                let matches = |f: &FormFieldSnapshot| {
                    f.options
                        .iter()
                        .any(|o| o.trim().eq_ignore_ascii_case(ans.trim()))
                };
                if !matches(field) {
                    // Only fill the selected sibling, never attempt to fill() a radio input.
                    let selected_sibling = fields
                        .iter()
                        .any(|f| f.field_type == "radio" && f.name == field.name && matches(f));
                    if selected_sibling {
                        continue;
                    }
                    missing.push(MissingQuestion {
                        selector: field.selector.clone(),
                        question: field.label.clone(),
                        is_sensitive: is_sensitive_question(&field.label),
                        options: field.options.clone(),
                    });
                    continue;
                }
                ans = "true".into();
            } else if kind == FillKind::Checkbox {
                ans = match ans.trim().to_lowercase().as_str() {
                    "true" | "yes" | "on" | "agree" | "i agree" => "true".into(),
                    "false" | "no" | "off" | "disagree" | "i disagree" => "false".into(),
                    _ => {
                        missing.push(MissingQuestion {
                            selector: field.selector.clone(),
                            question: field.label.clone(),
                            is_sensitive: is_sensitive_question(&field.label),
                            options: field.options.clone(),
                        });
                        continue;
                    }
                };
            } else if kind == FillKind::Select {
                if let Some(option) = field
                    .options
                    .iter()
                    .find(|o| o.trim().eq_ignore_ascii_case(ans.trim()))
                {
                    ans = option.clone();
                } else {
                    missing.push(MissingQuestion {
                        selector: field.selector.clone(),
                        question: field.label.clone(),
                        is_sensitive: is_sensitive_question(&field.label),
                        options: field.options.clone(),
                    });
                    continue;
                }
            }
            summary.insert(field.label.clone(), Value::String(ans.clone()));
            actions.push(FillAction {
                selector: field.selector.clone(),
                kind,
                value: ans,
            });
            continue;
        }

        let sensitive = is_sensitive_question(&field.label);
        if sensitive {
            missing.push(MissingQuestion {
                selector: field.selector.clone(),
                question: field.label.clone(),
                is_sensitive: true,
                options: field.options.clone(),
            });
            continue;
        }

        // Select/checkbox/radio custom questions without saved answers should be asked explicitly
        if matches!(
            field.field_type.as_str(),
            "select" | "select-one" | "checkbox" | "radio" | "file"
        ) {
            if field.required {
                missing.push(MissingQuestion {
                    selector: field.selector.clone(),
                    question: field.label.clone(),
                    is_sensitive: false,
                    options: field.options.clone(),
                });
            }
            continue;
        }

        // Open-ended text/textarea question -> answer strictly from EvidenceBank + Dossier
        if field.required || field.field_type == "textarea" {
            match answer_from_evidence(field, profile, dossier, opp, llm).await? {
                AnswerOutcome::Answered(ans) => {
                    summary.insert(field.label.clone(), Value::String(ans.clone()));
                    actions.push(FillAction {
                        selector: field.selector.clone(),
                        kind: FillKind::Text,
                        value: ans,
                    });
                }
                AnswerOutcome::Unknown => {
                    missing.push(MissingQuestion {
                        selector: field.selector.clone(),
                        question: field.label.clone(),
                        is_sensitive: false,
                        options: field.options.clone(),
                    });
                }
            }
        }
    }

    Ok(FieldResolution {
        actions,
        filled_summary: Value::Object(summary),
        missing_questions: missing,
    })
}

fn find_answer_in_bank(saved: &[AnswerBankRow], label: &str) -> Option<String> {
    let q_lower = label.trim().to_lowercase();
    if q_lower.is_empty() {
        return None;
    }
    saved.iter().find_map(|r| {
        let pat = r.question_pattern.trim().to_lowercase();
        if !pat.is_empty() && (q_lower.contains(&pat) || pat.contains(&q_lower)) {
            Some(r.answer.clone())
        } else {
            None
        }
    })
}

enum AnswerOutcome {
    Answered(String),
    Unknown,
}

async fn answer_from_evidence(
    field: &FormFieldSnapshot,
    profile: &UserProfile,
    dossier: Option<&Dossier>,
    opp: &Opportunity,
    llm: &dyn LlmProvider,
) -> anyhow::Result<AnswerOutcome> {
    let mut relevant = profile.evidence_bank.search(&field.label);
    if relevant.is_empty() {
        relevant = profile.evidence_bank.entries.iter().take(6).collect();
    } else {
        relevant.truncate(6);
    }

    let evidence_text = relevant
        .iter()
        .map(|e| match &e.details {
            Some(d) => format!("- {} ({})", e.claim, d),
            None => format!("- {}", e.claim),
        })
        .collect::<Vec<_>>()
        .join("\n");

    let hook = dossier.and_then(|d| d.hook.as_deref()).unwrap_or("-");
    let company_summary = dossier
        .and_then(|d| d.company_summary.as_deref())
        .unwrap_or(opp.description.as_deref().unwrap_or("-"));

    let sys = "You answer job application questions concisely and honestly for a candidate.\n\
        RULES:\n\
        1. Ground every personal claim ONLY in the Verified Evidence Bank.\n\
        2. If the question asks for a personal fact, visa/authorization status, salary, or metric NOT present in the evidence, return {\"unknown\": true, \"answer\": null}.\n\
        3. Otherwise return {\"unknown\": false, \"answer\": \"2-4 crisp sentences\"}.";

    let user = format!(
        "Company: {} ({})\nCompany Context: {}\nHook: {}\n\nVerified Evidence:\n{}\n\nApplication Question: {}",
        opp.company, opp.title, company_summary, hook, evidence_text, field.label
    );

    let req = CompletionRequest::new(vec![ChatMessage::system(sys), ChatMessage::user(user)])
        .with_temperature(0.2);

    let resp = llm.complete(req).await?;
    let trimmed = strip_json_fences(&resp.content);
    if let Ok(parsed) = serde_json::from_str::<LlmQuestionAnswer>(trimmed) {
        if parsed.unknown {
            return Ok(AnswerOutcome::Unknown);
        }
        if let Some(ans) = parsed.answer.filter(|s| !s.trim().is_empty()) {
            return Ok(AnswerOutcome::Answered(ans));
        }
    }

    // Malformed or unstructured model output is never evidence for a personal claim.
    Ok(AnswerOutcome::Unknown)
}

fn strip_json_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after) = trimmed.strip_prefix("```json") {
        if let Some(inner) = after.strip_suffix("```") {
            return inner.trim();
        }
    }
    if let Some(after) = trimmed.strip_prefix("```") {
        if let Some(inner) = after.strip_suffix("```") {
            return inner.trim();
        }
    }
    trimmed
}

#[derive(Debug, Deserialize)]
struct LlmQuestionAnswer {
    unknown: bool,
    #[serde(default)]
    answer: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_core::evidence::{Evidence, EvidenceCategory};
    use get_hired_core::types::SourceKind;
    use get_hired_llm::faux::FauxProvider;

    #[tokio::test]
    async fn explicit_answers_select_only_the_chosen_radio_and_consent() {
        let profile = UserProfile::new("Ada", "ada@example.com");
        let field = |selector: &str, label: &str, kind: &str, name: &str, options: &[&str]| {
            FormFieldSnapshot {
                selector: selector.into(),
                label: label.into(),
                name: Some(name.into()),
                field_type: kind.into(),
                required: true,
                options: options.iter().map(|s| (*s).into()).collect(),
                current_value: None,
            }
        };
        let fields = vec![
            field(
                "#yes",
                "Work authorization Yes",
                "radio",
                "auth",
                &["yes", "Yes"],
            ),
            field(
                "#no",
                "Work authorization No",
                "radio",
                "auth",
                &["no", "No"],
            ),
            field("#consent", "Email consent", "checkbox", "consent", &[]),
            field(
                "#sponsorship",
                "Visa sponsorship",
                "select",
                "visa",
                &["Yes", "No"],
            ),
        ];
        let answers = [
            ("work authorization", "Yes"),
            ("email consent", "yes"),
            ("visa sponsorship", "no"),
        ]
        .into_iter()
        .map(|(pattern, answer)| AnswerBankRow {
            id: pattern.into(),
            question_pattern: pattern.into(),
            answer: answer.into(),
            is_sensitive: true,
            created_at: String::new(),
        })
        .collect::<Vec<_>>();
        let opp = Opportunity::new("Engineer", "Acme", SourceKind::Greenhouse);
        let llm = FauxProvider::new();
        let result = resolve_form_fields(&fields, &profile, &answers, None, &opp, &llm)
            .await
            .unwrap();
        assert!(result.missing_questions.is_empty());
        assert_eq!(result.actions.len(), 3);
        assert_eq!(result.actions[0].selector, "#yes");
        assert_eq!(result.actions[0].kind, FillKind::Radio);
        assert_eq!(result.actions[0].value, "true");
        assert_eq!(result.actions[1].value, "true");
        assert_eq!(result.actions[2].value, "No");
        assert!(llm.get_requests().is_empty());
    }

    #[tokio::test]
    async fn malformed_model_answer_is_a_missing_question() {
        let field = FormFieldSnapshot {
            selector: "#why".into(),
            label: "Why join?".into(),
            name: Some("why".into()),
            field_type: "textarea".into(),
            required: true,
            options: vec![],
            current_value: None,
        };
        let result = resolve_form_fields(
            &[field],
            &UserProfile::new("Ada", "ada@example.com"),
            &[],
            None,
            &Opportunity::new("Engineer", "Acme", SourceKind::Greenhouse),
            &FauxProvider::new(),
        )
        .await
        .unwrap();
        assert!(result.actions.is_empty());
        assert_eq!(result.missing_questions.len(), 1);
    }

    #[tokio::test]
    async fn test_sensitive_question_flags_and_answer_bank_reuses() {
        let faux = FauxProvider::new();
        faux.queue_response(
            serde_json::json!({
                "unknown": false,
                "answer": "I built distributed-cache in Rust and admire your storage work."
            })
            .to_string(),
        );

        let mut profile = UserProfile::new("Ada Lovelace", "ada@example.com");
        profile.linkedin = Some("https://linkedin.com/in/ada".to_string());
        profile.evidence_bank.add(Evidence::new(
            EvidenceCategory::Project,
            "Built distributed-cache in Rust",
            "github",
        ));

        let fields = vec![
            FormFieldSnapshot {
                selector: "#first_name".to_string(),
                label: "First Name".to_string(),
                name: Some("first_name".to_string()),
                field_type: "text".to_string(),
                required: true,
                options: vec![],
                current_value: None,
            },
            FormFieldSnapshot {
                selector: "#auth".to_string(),
                label: "Are you legally authorized to work in the US?".to_string(),
                name: Some("work_auth".to_string()),
                field_type: "select".to_string(),
                required: true,
                options: vec!["Yes".to_string(), "No".to_string()],
                current_value: None,
            },
            FormFieldSnapshot {
                selector: "#why".to_string(),
                label: "Why do you want to work here?".to_string(),
                name: Some("why".to_string()),
                field_type: "textarea".to_string(),
                required: true,
                options: vec![],
                current_value: None,
            },
        ];

        let opp = Opportunity::new("Rust Eng", "Acme", SourceKind::Greenhouse);

        // Pass 1: work_auth is missing and flagged as sensitive
        let res1 = resolve_form_fields(&fields, &profile, &[], None, &opp, &faux)
            .await
            .unwrap();
        assert_eq!(res1.missing_questions.len(), 1);
        assert!(res1.missing_questions[0].is_sensitive);
        assert_eq!(res1.actions.len(), 2); // First Name + Why

        // Pass 2: after user saves answer to AnswerBank, zero missing questions
        faux.queue_response(
            serde_json::json!({
                "unknown": false,
                "answer": "I built distributed-cache in Rust and admire your storage work."
            })
            .to_string(),
        );
        let saved = vec![AnswerBankRow {
            id: "a1".to_string(),
            question_pattern: "authorized to work".to_string(),
            answer: "Yes".to_string(),
            is_sensitive: true,
            created_at: "2026-11-29".to_string(),
        }];
        let res2 = resolve_form_fields(&fields, &profile, &saved, None, &opp, &faux)
            .await
            .unwrap();
        assert!(res2.missing_questions.is_empty());
        assert_eq!(res2.actions.len(), 3);
    }
}
