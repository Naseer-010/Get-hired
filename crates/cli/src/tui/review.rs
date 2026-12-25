//! Dashboard review actions and their human-readable previews.
use super::*;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Approve,
    Skip,
    Complete,
}

impl TuiState {
    pub(super) fn decisions(&self) -> &'static [Decision] {
        use Decision::*;
        match self.active_tab {
            Tab::DraftsTracking => {
                let Some(item) = self.drafts.get(self.selected_draft) else {
                    return &[];
                };
                if !matches!(
                    item.draft.status.as_str(),
                    "pending_approval" | "edited" | "generated"
                ) {
                    return &[];
                }
                if item.draft.channel == "email"
                    && item
                        .destination
                        .as_deref()
                        .is_some_and(|to| !to.trim().is_empty())
                {
                    &[Approve, Skip]
                } else {
                    &[Skip]
                }
            }
            Tab::Applications => {
                let Some(item) = self.applications.get(self.selected_app) else {
                    return &[];
                };
                let app = &item.application;
                let data = form(item);
                match app.status.as_str() {
                    "pending_approval" if data.is_object() && !blocked(&data) => &[Approve, Skip],
                    "filling" if data["__captcha"] == true => &[Complete, Skip],
                    "pending_approval" | "filling" | "failed" => &[Skip],
                    _ => &[],
                }
            }
            _ => &[],
        }
    }

    pub(super) fn decision_for(&self, key: KeyCode) -> Option<Decision> {
        let action = match key {
            KeyCode::Char('a') => Decision::Approve,
            KeyCode::Char('x') => Decision::Skip,
            KeyCode::Char('c') => Decision::Complete,
            _ => return None,
        };
        self.decisions().contains(&action).then_some(action)
    }

    pub(super) async fn decide(&self, pipeline: &Pipeline, decision: Decision) -> Result<String> {
        anyhow::ensure!(
            self.decisions().contains(&decision),
            "Review no longer available"
        );
        match self.active_tab {
            Tab::DraftsTracking => {
                let item = &self.drafts[self.selected_draft];
                if decision == Decision::Approve {
                    return pipeline.approve_reviewed_draft(item).await;
                }
                pipeline.skip_draft(&item.draft.id).await?;
                Ok(format!("Skipped draft for {}", item.company))
            }
            Tab::Applications => {
                let item = &self.applications[self.selected_app];
                match decision {
                    Decision::Approve => pipeline.approve_reviewed_application(item).await,
                    Decision::Skip => {
                        pipeline.skip_application(&item.application.id).await?;
                        Ok(format!("Skipped application to {}", item.company))
                    }
                    Decision::Complete => {
                        pipeline
                            .mark_application_completed(&item.application.id)
                            .await?;
                        Ok(format!("Recorded manual submission to {}", item.company))
                    }
                }
            }
            _ => anyhow::bail!("Select a draft or application"),
        }
    }
}

pub(super) fn confirmation(
    state: &TuiState,
    decision: Decision,
    dry_run: bool,
) -> Vec<Line<'static>> {
    let (action, target, role) = if state.active_tab == Tab::DraftsTracking {
        let item = &state.drafts[state.selected_draft];
        let label = match decision {
            Decision::Skip => "Skip this draft?",
            _ if dry_run => "Simulate email delivery?",
            _ => "Send this email now?",
        };
        (
            label,
            format!(
                "To {} · {}",
                item.name,
                item.destination.as_deref().unwrap_or(&item.draft.channel)
            ),
            format!("{} · {}", item.company, item.title),
        )
    } else {
        let item = &state.applications[state.selected_app];
        let label = match decision {
            Decision::Skip => "Skip this application?",
            Decision::Complete => "Already submitted in your browser?",
            _ if dry_run => "Simulate submission?",
            _ => "Submit this application now?",
        };
        (
            label,
            item.application.platform.clone(),
            format!("{} · {}", item.company, item.title),
        )
    };
    let consequence = match decision {
        Decision::Skip => "Marks this item skipped in your workspace.",
        Decision::Complete => "Records a manual submission. No form will be sent.",
        Decision::Approve if dry_run => "Nothing will be sent. The item stays pending.",
        Decision::Approve => "Live delivery can happen immediately.",
    };
    vec![
        item_title(action.into()),
        Line::raw(target),
        Line::raw(role),
        Line::default(),
        Line::raw(consequence),
    ]
}

fn form(item: &ApplicationReview) -> Value {
    item.application
        .form_data
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default()
}

fn blocked(data: &Value) -> bool {
    data["__captcha"] == true
        || !data["__pending_question"].is_null()
        || !data["__fill_errors"].is_null()
}

fn draft_preview(item: &DraftReview, evidence: &[EvidenceRow]) -> Vec<Line<'static>> {
    let draft = &item.draft;
    let mut lines = vec![
        item_title(format!("{} · {}", item.company, item.title)),
        Line::raw(format!(
            "To {} · {}",
            item.name,
            item.destination
                .as_deref()
                .unwrap_or("Destination unavailable")
        )),
    ];
    if draft.channel == "email" {
        lines.push(Line::raw(format!(
            "Subject: {}",
            draft
                .subject
                .clone()
                .unwrap_or_else(|| format!("{} — {}", item.title, item.company))
        )));
    } else {
        lines.push(Line::raw(format!(
            "Manual delivery · get-hired drafts handoff {}",
            draft.id
        )));
    }
    if let Some(hook) = &draft.hook {
        lines.push(Line::styled(hook.clone(), Style::default().fg(MUTED)));
    }
    if let Some(reply) = &item.reply {
        push_prose(
            &mut lines,
            &format!("Reply: {reply}"),
            Style::default().fg(SIGNAL),
        );
    } else if let Some(time) = &item.next_followup {
        lines.push(Line::raw(format!("Next follow-up · {time}")));
    }
    lines.push(Line::default());
    push_prose(&mut lines, &draft.body, Style::default());
    section(&mut lines, "Supporting evidence");
    let ids = draft
        .evidence_refs
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
        .unwrap_or_default();
    if ids.is_empty() {
        lines.push(Line::raw(
            "No linked evidence. Check each claim before sending.",
        ));
    }
    for id in ids {
        if let Some(entry) = evidence.iter().find(|entry| entry.id == id) {
            push_prose(
                &mut lines,
                &format!("• {} · {}", entry.claim, entry.source),
                Style::default(),
            );
        } else {
            lines.push(Line::raw(format!("Missing evidence · {id}")));
        }
    }
    lines.push(Line::default());
    lines.push(Line::raw(format!(
        "Draft · {} · {}",
        draft.status, draft.id
    )));
    lines
}

fn form_preview(item: &ApplicationReview) -> Vec<Line<'static>> {
    let app = &item.application;
    let data = form(item);
    let mut lines = vec![item_title(format!("{} · {}", item.company, item.title))];
    if let Some(question) = data["__pending_question"].as_str() {
        lines.push(item_title(format!("Needs an answer · {question}")));
        lines.push(Line::raw("Save your answer with get-hired answers add."));
    }
    if data["__captcha"] == true {
        lines.push(item_title(
            "CAPTCHA · Finish in your browser before recording submission.".into(),
        ));
    }
    if let Some(errors) = data.get("__fill_errors") {
        lines.push(Line::raw(format!("Needs correction · {errors}")));
    }
    if matches!(app.status.as_str(), "failed" | "filling") && data["__captcha"] != true {
        lines.push(Line::raw(format!(
            "After corrections, run /apply prepare {} in chat.",
            app.id
        )));
    }
    if let Some(url) = data["__apply_url"].as_str().or(item.url.as_deref()) {
        lines.push(Line::raw(format!("Destination · {url}")));
    }
    lines.push(Line::raw(format!(
        "Screenshot · {}",
        app.screenshot_path.as_deref().unwrap_or("Unavailable")
    )));
    if let Some(date) = &app.submitted_at {
        lines.push(Line::raw(format!("Submitted · {date}")));
    }
    section(&mut lines, "Form answers");
    let fields = data.get("filled_preview").unwrap_or(&data);
    let visible = crate::chat::visible_application_fields(Some(fields));
    if let Some(fields) = visible.as_object().filter(|fields| !fields.is_empty()) {
        for (label, value) in fields {
            let answer = value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            push_prose(&mut lines, &format!("{label} · {answer}"), Style::default());
        }
    } else {
        lines.push(Line::raw("No saved answers to display."));
    }
    lines.push(Line::default());
    lines.push(Line::raw(format!(
        "Application · {} · {}",
        app.status, app.id
    )));
    lines
}

pub(super) fn draw_reviews(f: &mut Frame, area: Rect, state: &TuiState) -> DocumentViewport {
    let drafts = state.active_tab == Tab::DraftsTracking;
    let (selected, count, title) = if drafts {
        (state.selected_draft, state.drafts.len(), "Drafts")
    } else {
        (state.selected_app, state.applications.len(), "Applications")
    };
    if count == 0 {
        let hint = if drafts {
            "No drafts yet. Use /run in chat to research matches and prepare outreach."
        } else {
            "No applications yet. Check browser setup with get-hired doctor before preparing forms."
        };
        return draw_document(f, area, " Next step ", vec![Line::raw(hint)], 0);
    }
    let [list, detail] = Layout::vertical([
        Constraint::Length((area.height / 3).clamp(3, 10)),
        Constraint::Min(1),
    ])
    .areas(area);
    let capacity = usize::from(list.height.saturating_sub(2));
    let first = selected.saturating_sub(capacity.saturating_sub(1));
    let rows = (first..count).take(capacity).map(|index| {
        let (status, company, label, channel) = if drafts {
            let item = &state.drafts[index];
            let status = if item.reply.is_some() {
                "Reply"
            } else {
                &item.draft.status
            };
            (status, &item.company, &item.name, &item.draft.channel)
        } else {
            let item = &state.applications[index];
            (
                &*item.application.status,
                &item.company,
                &item.title,
                &item.application.platform,
            )
        };
        let status = match status {
            "pending_approval" => "Review",
            "filling" => "In progress",
            other => other,
        };
        let marker = if index == selected { "›" } else { " " };
        let mut cells = vec![marker, status, company.as_str(), label.as_str()];
        if list.width >= 60 {
            cells.push(channel);
        }
        let row = Row::new(cells);
        if index == selected {
            row.style(
                Style::default()
                    .bg(SELECTION)
                    .fg(TEXT)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            row
        }
    });
    let mut header = vec![
        "",
        "Status",
        "Company",
        if drafts { "Recipient" } else { "Role" },
    ];
    let mut widths = vec![
        Constraint::Length(1),
        Constraint::Length(if list.width >= 60 { 11 } else { 8 }),
        Constraint::Fill(2),
        Constraint::Fill(3),
    ];
    if list.width >= 60 {
        header.push(if drafts { "Channel" } else { "Platform" });
        widths.push(Constraint::Length(11));
    }
    f.render_widget(
        Table::new(rows, widths)
            .header(Row::new(header).style(Style::default().fg(MUTED)))
            .block(surface(format!(" {title} · {} of {count} ", selected + 1))),
        list,
    );
    let (title, lines) = if drafts {
        (
            " Message ",
            draft_preview(&state.drafts[selected], &state.evidence),
        )
    } else {
        (
            " Application details ",
            form_preview(&state.applications[selected]),
        )
    };
    draw_document(f, detail, title, lines, state.scroll)
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_store::models::{ApplicationRow, DraftRow};
    use ratatui::backend::TestBackend;
    use serde_json::json;

    fn draft() -> DraftReview {
        DraftReview {
            draft: DraftRow {
                id: "draft-id".into(),
                opportunity_id: "role-id".into(),
                contact_id: "contact-id".into(),
                channel: "email".into(),
                subject: Some("Rust at Acme".into()),
                body: "Hello Ada".into(),
                hook: Some("Follow-up #1".into()),
                evidence_refs: Some(json!(["evidence"]).to_string()),
                status: "pending_approval".into(),
                created_at: String::new(),
            },
            title: "Engineer".into(),
            company: "Acme".into(),
            name: "Ada".into(),
            destination: Some("ada@example.org".into()),
            reply: None,
            next_followup: None,
        }
    }

    #[tokio::test]
    async fn review_identifies_the_recipient_and_restricts_irreversible_keys() {
        let db = Database::in_memory().await.unwrap();
        let mut state = TuiState::load(&db, 0.7, false).await.unwrap();
        state.navigate(Tab::DraftsTracking);
        assert!(state.decisions().is_empty());
        state.drafts.push(draft());
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &AppConfig::default(), &state, false);
            })
            .unwrap();
        let text = |terminal: &Terminal<TestBackend>| {
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };
        let preview = text(&terminal);
        for expected in [
            "›",
            "To Ada · ada@example.org",
            "Acme · Engineer",
            "Follow-up #1",
            "Hello Ada",
            "a approve",
        ] {
            assert!(preview.contains(expected), "{expected} missing: {preview}");
        }
        let decision = state.decision_for(KeyCode::Char('a')).unwrap();
        terminal
            .draw(|f| assert!(draw_confirmation(f, &state, decision, false)))
            .unwrap();
        let prompt = text(&terminal);
        for expected in [
            "Confirm · LIVE",
            "Send this email now?",
            "ada@example.org",
            "y confirm",
            "Esc cancel",
        ] {
            assert!(prompt.contains(expected));
        }
        terminal
            .draw(|f| assert!(draw_confirmation(f, &state, decision, true)))
            .unwrap();
        assert!(text(&terminal).contains("Nothing will be sent"));
        state.drafts[0].draft.channel = "linkedin".into();
        assert_eq!(state.decisions(), &[Decision::Skip]);
        state.drafts[0].draft.status = "sent".into();
        assert!(state.decisions().is_empty());
    }

    #[tokio::test]
    async fn show_form_answers_and_blockers_without_automation_metadata() {
        let db = Database::in_memory().await.unwrap();
        let mut state = TuiState::load(&db, 0.7, false).await.unwrap();
        state.navigate(Tab::Applications);
        state.applications.push(ApplicationReview {
            application: ApplicationRow {
                id: "id".into(),
                opportunity_id: "role".into(),
                platform: "lever".into(),
                status: "filling".into(),
                form_data: Some(json!({"__pending_question":"Start date?", "filled_preview":{"Name":"Ada"}, "__review_token":"secret", "__submit_selector":"button"}).to_string()),
                screenshot_path: None,
                submitted_at: None,
                created_at: String::new(),
            },
            company: "Acme".into(),
            title: "Engineer".into(),
            url: None,
        });
        let preview = form_preview(&state.applications[0])
            .into_iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(preview.contains("Start date?"));
        assert!(preview.contains("Name · Ada"));
        assert!(!preview.contains("secret") && !preview.contains("button"));
        assert_eq!(state.decisions(), &[Decision::Skip]);
        state.applications[0].application.form_data = Some(json!({"__captcha":true}).to_string());
        assert_eq!(state.decisions(), &[Decision::Complete, Decision::Skip]);
        state.applications[0].application.status = "pending_approval".into();
        assert_eq!(state.decisions(), &[Decision::Skip]);
        state.applications[0].application.form_data = Some(json!({"Name":"Ada"}).to_string());
        assert_eq!(state.decisions(), &[Decision::Approve, Decision::Skip]);
        state.applications[0].application.status = "submitted".into();
        assert!(state.decisions().is_empty());
    }
}
