use serde::Deserialize;
use indexmap::IndexMap;
use std::{fs, io::Write, path::Path};

fn main() -> anyhow::Result<()> {
    // 1. Load survey metadata
    let meta: SurveyMeta = {
        let s = fs::read_to_string("survey_meta.toml")?;
        toml::from_str(&s)?
    };

    // 2. Load spreadsheet rows
    let rows = read_rows("questions.csv")?;

let errors = validate_rows(&rows);
if !errors.is_empty() {
    let report = errors.join("\n");
    fs::write("validation_errors.txt", &report)?;
    eprintln!("Validation failed. See validation_errors.txt:");
    eprintln!("{}", report);
    return Err(anyhow::anyhow!("Fix the CSV errors above and re-run qforge."));
}

    // 3. Global scoring config
    let scoring_cfg = ScoringConfig {
        direction_normal: "increasing".to_string(),
        direction_reverse: "decreasing".to_string(),
    };

    // 4. Build TOML questions + flags
    let mut questions_toml = Vec::new();
    let mut flags_toml = Vec::new();

    for r in &rows {
        let choices = if r.choices.trim().is_empty() {
            Vec::new()
        } else {
            r.choices.split('|').map(|s| s.trim().to_string()).collect()
        };

        let group_2 = opt_str(&r.group_2);

        let value_map = if r.value_map.trim().is_empty() {
            None
        } else {
            let vals = r
                .value_map
                .split(',')
                .map(|s| s.trim().parse::<i32>())
                .collect::<Result<Vec<_>, _>>()?;
            Some(vals)
        };

        let q = QuestionToml {
            id: r.id.clone(),
            text: r.text.clone(),
            qtype: r.qtype.clone(),
            choices,
            direction: opt_str(&r.direction),
            direction_2: opt_str(&r.direction_2),
            group: opt_str(&r.group),
            group_2,
            show_if: opt_str(&r.show_if),
            scale_min_label: opt_str(&r.scale_min_label),
            scale_mid_label: opt_str(&r.scale_mid_label),
            scale_max_label: opt_str(&r.scale_max_label),
            value_map,
        };
        questions_toml.push(q);

        if !r.flag.trim().is_empty() && !r.flag_condition.trim().is_empty() {
            flags_toml.push(FlagToml {
                name: r.flag.trim().to_string(),
                condition: r.flag_condition.trim().to_string(),
            });
        }
    }

    // 5. survey.toml
    let survey_toml = SurveyFile {
        survey: meta.clone(),
        scoring: scoring_cfg.clone(),
        questions: questions_toml.clone(),
        flags: flags_toml.clone(),
    };
    write_toml("survey.toml", &survey_toml)?;

    // 6. scoring.toml
    let scoring_spec = build_scoring_spec(&scoring_cfg, &questions_toml, &flags_toml);
    write_toml("scoring.toml", &scoring_spec)?;

    // 6b. Load scoring.csv and generate scoring_spec.toml,
    //     create_scores.sql and scoring_schema.md
    let scoring_rows = read_scoring_rows("scoring.csv")?;
    let scoring_spec_csv = build_scoring_spec_from_csv(&scoring_rows)?;
    write_toml("scoring_spec.toml", &scoring_spec_csv)?;
    let scores_sql = build_scores_sql(&meta.id, &scoring_rows);
    fs::write("create_scores.sql", scores_sql)?;
    let scoring_schema_md = build_scoring_schema_md(&meta, &scoring_rows);
    fs::write("scoring_schema.md", scoring_schema_md)?;

    // 7. create_responses.sql
    let sql = build_sql_schema(&meta.id, &questions_toml);
    fs::write("create_responses.sql", sql)?;

    // 8. questionnaire.html
    let template = default_template_html();
    let questionnaire_html = render_full_questionnaire_html(&template, &meta, &questions_toml);
    fs::write("questionnaire.html", questionnaire_html)?;

    // 9. README.md
    let readme = build_readme(&meta, &questions_toml);
    fs::write("README.md", readme)?;

    println!("Generated survey.toml, scoring.toml, scoring_spec.toml, create_responses.sql, create_scores.sql, questionnaire.html, scoring_schema.md, README.md");
    Ok(())
}

// ---------------- Spreadsheet row ----------------

#[derive(Debug, Deserialize)]
struct Row {
    id: String,
    text: String,
    qtype: String,
    #[serde(default)]
    choices: String,
    #[serde(default)]
    direction: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    direction_2: String,
    #[serde(default)]
    group_2: String,
    #[serde(default)]
    show_if: String,
    #[serde(default)]
    scale_min_label: String,
    #[serde(default)]
    scale_mid_label: String,
    #[serde(default)]
    scale_max_label: String,
    #[serde(default)]
    value_map: String,
    #[serde(default)]
    flag: String,
    #[serde(default)]
    flag_condition: String,
/// Free-text column for clinician notes. Read from CSV but intentionally not used in output    
    #[allow(dead_code)]
    #[serde(default)]
    notes: String,
}

// ---------------- Scoring Spreadsheet row ----------------

#[derive(Debug, Deserialize)]
struct ScoringRow {
    group: String,
    group_type: String,
    questions: String,
    operation: String,
    multiplier: String,
    #[serde(default)]
    band_mild: String,
    #[serde(default)]
    band_moderate: String,
    #[serde(default)]
    band_severe: String,
    #[serde(default)]
    band_extreme: String,
    #[serde(default)]
    threshold_logic: String,
    report_label: String,
    #[serde(default)]
    notes: String,
}

// ---------------- Scoring Entry ----------------

#[derive(Debug, serde::Serialize, Clone)]
struct ScoringEntry {
    group: String,
    group_type: String,
    questions: Vec<String>,
    operation: String,
    multiplier: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    band_mild: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    band_moderate: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    band_severe: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    band_extreme: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    threshold_logic: Option<String>,
    report_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
}

// ---------------- TOML models ----------------

#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
struct SurveyMeta {
    id: String,
    title: String,
    version: String,
    css_file: String,
    default_show: String,
    #[serde(default)]
    description: String,
}

#[derive(Debug, serde::Serialize, Clone)]
struct ScoringConfig {
    direction_normal: String,
    direction_reverse: String,
}

#[derive(Debug, serde::Serialize, Clone)]
struct QuestionToml {
    id: String,
    text: String,
    #[serde(rename = "type")]
    qtype: String,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    choices: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction_2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    group_2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    show_if: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scale_min_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scale_mid_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scale_max_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    value_map: Option<Vec<i32>>,
}

#[derive(Debug, serde::Serialize, Clone)]
struct FlagToml {
    name: String,
    condition: String,
}

#[derive(Debug, serde::Serialize)]
struct SurveyFile {
    survey: SurveyMeta,
    scoring: ScoringConfig,
    #[serde(rename = "question")]
    questions: Vec<QuestionToml>,
    #[serde(skip_serializing_if = "Vec::is_empty", rename = "flag")]
    flags: Vec<FlagToml>,
}

#[derive(Debug, serde::Serialize)]
struct GroupToml {
    name: String,
    questions: Vec<String>,
    direction: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    value_map: Vec<Option<Vec<i32>>>,
}

#[derive(Debug, serde::Serialize)]
struct ScoringSpecToml {
    scoring: ScoringConfig,
    #[serde(rename = "group")]
    groups: Vec<GroupToml>,
    #[serde(skip_serializing_if = "Vec::is_empty", rename = "flag")]
    flags: Vec<FlagToml>,
}

#[derive(Debug, serde::Serialize)]
struct ScoringSpec {
    #[serde(rename = "score")]
    scores: Vec<ScoringEntry>,
}

// ---------------- IO helpers ----------------

fn read_rows(path: &str) -> anyhow::Result<Vec<Row>> {
    let mut rdr = csv::Reader::from_path(path)?;
    let mut out = Vec::new();
    for result in rdr.deserialize() {
        let row: Row = result?;
        out.push(row);
    }
    Ok(out)
}

fn read_scoring_rows(path: &str) -> anyhow::Result<Vec<ScoringRow>> {
    let mut rdr = csv::Reader::from_path(path)?;
    let mut out = Vec::new();
    for result in rdr.deserialize() {
        let row: ScoringRow = result?;
        out.push(row);
    }
    Ok(out)
}

fn parse_opt_i32(s: &str) -> anyhow::Result<Option<i32>> {
    if s.trim().is_empty() {
        Ok(None)
    } else {
        Ok(Some(s.trim().parse::<i32>()?))
    }
}

fn validate_rows(rows: &[Row]) -> Vec<String> {
    let mut errors: Vec<String> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for (i, r) in rows.iter().enumerate() {
        let line = i + 2; // +2 because row 1 is header

        // Duplicate IDs
        if !seen_ids.insert(r.id.clone()) {
            errors.push(format!("Row {line}: Duplicate id '{}'", r.id));
        }

        // Likert must have choices
        if r.qtype == "likert" && r.choices.trim().is_empty() {
            errors.push(format!("Row {line} ({}): type 'likert' requires choices", r.id));
        }

        // ss and ms must have choices
        if (r.qtype == "ss" || r.qtype == "ms") && r.choices.trim().is_empty() {
            errors.push(format!("Row {line} ({}): type '{}' requires choices", r.id, r.qtype));
        }

        // value_map count must match choices count
        if !r.value_map.trim().is_empty() && !r.choices.trim().is_empty() {
            let choice_count = r.choices.split('|').count();
            let map_count = r.value_map.split(',').count();
            if choice_count != map_count {
                errors.push(format!(
                    "Row {line} ({}): value_map has {map_count} values but choices has {choice_count}",
                    r.id
                ));
            }
        }

        // direction must be normal, rev, or empty
        if !r.direction.trim().is_empty()
            && r.direction.trim() != "normal"
            && r.direction.trim() != "rev"
        {
            errors.push(format!(
                "Row {line} ({}): direction '{}' is not 'normal' or 'rev'",
                r.id, r.direction.trim()
            ));
        }

        // direction_2 must be normal, rev, or empty
	if !r.direction_2.trim().is_empty()
            && r.direction_2.trim() != "normal"
            && r.direction_2.trim() != "rev"
        {
            errors.push(format!(
                "Row {line} ({}): direction_2 '{}' is not 'normal' or 'rev'",
                r.id, r.direction_2.trim()
            ));
        }

        // flag without flag_condition is suspicious
        if !r.flag.trim().is_empty() && r.flag_condition.trim().is_empty() {
            errors.push(format!(
                "Row {line} ({}): has flag '{}' but no flag_condition",
                r.id, r.flag.trim()
            ));
        }
    }

    errors
}

fn opt_str(s: &str) -> Option<String> {
    if s.trim().is_empty() {
        None
    } else {
        Some(s.trim().to_string())
    }
}

fn write_toml<P: AsRef<Path>, T: ?Sized + serde::Serialize>(path: P, value: &T) -> anyhow::Result<()> {
    let s = toml::to_string_pretty(value)?;
    let mut f = fs::File::create(path)?;
    f.write_all(s.as_bytes())?;
    Ok(())
}

// ---------------- scoring.toml builder ----------------

fn build_scoring_spec_from_csv(rows: &[ScoringRow]) -> anyhow::Result<ScoringSpec> {
    let mut scores = Vec::new();

    for r in rows {
        let questions: Vec<String> = r.questions
            .split('|')
            .map(|s| s.trim().to_string())
            .collect();

        let multiplier: f32 = if r.multiplier.trim().is_empty() {
            1.0
        } else {
            r.multiplier.trim().parse()?
        };

        scores.push(ScoringEntry {
            group: r.group.clone(),
            group_type: r.group_type.clone(),
            questions,
            operation: r.operation.clone(),
            multiplier,
            band_mild: parse_opt_i32(&r.band_mild)?,
            band_moderate: parse_opt_i32(&r.band_moderate)?,
            band_severe: parse_opt_i32(&r.band_severe)?,
            band_extreme: parse_opt_i32(&r.band_extreme)?,
            threshold_logic: if r.threshold_logic.trim().is_empty() {
                None
            } else {
                Some(r.threshold_logic.trim().to_string())
            },
            report_label: r.report_label.clone(),
            notes: if r.notes.trim().is_empty() {
                None
            } else {
                Some(r.notes.trim().to_string())
            },
        });
    }

    Ok(ScoringSpec { scores })
}

fn build_scoring_spec(
    scoring_cfg: &ScoringConfig,
    questions: &[QuestionToml],
    flags: &[FlagToml],
) -> ScoringSpecToml {
    let mut groups_map: IndexMap<String, GroupToml> = IndexMap::new();

    // Primary groups
    for q in questions {
        if let Some(group_name) = &q.group {
            let entry = groups_map.entry(group_name.clone()).or_insert_with(|| GroupToml {
                name: group_name.clone(),
                questions: Vec::new(),
                direction: Vec::new(),
                value_map: Vec::new(),
            });
            entry.questions.push(q.id.clone());
            entry.direction.push(
                q.direction.clone().unwrap_or_else(|| "normal".to_string()));
            entry.value_map.push(q.value_map.clone());
        }
    }

    // Secondary groups (group_2)
    for q in questions {
        if let Some(group_name) = &q.group_2 {
            let key = format!("g2_{}", group_name);
            let entry = groups_map.entry(key).or_insert_with(|| GroupToml {
                name: format!("[group_2] {}", group_name),
                questions: Vec::new(),
                direction: Vec::new(),
                value_map: Vec::new(),
            });
            entry.questions.push(q.id.clone());
            entry.direction.push(
                q.direction_2.clone().unwrap_or_else(|| "normal".to_string()));
            entry.value_map.push(q.value_map.clone());
        }
    }

    ScoringSpecToml {
        scoring: scoring_cfg.clone(),
        groups: groups_map.into_values().collect(),
        flags: flags.to_vec(),
    }
}

// ---------------- SQL schema builder ----------------

fn build_sql_schema(survey_id: &str, questions: &[QuestionToml]) -> String {
    let mut cols = Vec::new();

    cols.push("id BIGINT AUTO_INCREMENT PRIMARY KEY".to_string());
    cols.push("session_id VARCHAR(64) NOT NULL".to_string());
    cols.push("pid VARCHAR(64) NOT NULL".to_string());
    cols.push("timepoint VARCHAR(32) NOT NULL".to_string());
    cols.push("submitted_at DATETIME DEFAULT CURRENT_TIMESTAMP".to_string());
    cols.push("completion_seconds INT".to_string());

    for q in questions {
        if matches!(
            q.qtype.as_str(),
            "info"
                | "title"
                | "divider"
                | "intro_standalone"
                | "intro_series"
                | "submit_standalone"
        ) {
            continue;
        }
        let sql_type = match q.qtype.as_str() {
            "likert" => "TINYINT",
            "scale_0_10" => "TINYINT",
            "ss" => "VARCHAR(255)",
            "ms" => "VARCHAR(512)", // store as "option1, option2, etc"
            "yn" => "ENUM('yes','no')",
            "ynna" => "ENUM('yes','no','na')",
            "short" => "VARCHAR(255)",
            "long" => "TEXT",
            _ => "VARCHAR(255)",
        };
        cols.push(format!("{} {}", q.id, sql_type));
    }

    format!(
        "CREATE TABLE responses_{sid} (\n    {cols},\n    INDEX (pid),\n    INDEX (timepoint)\n);\n",
        sid = survey_id,
        cols = cols.join(",\n    ")
    )
}

fn build_scores_sql(survey_id: &str, scoring_rows: &[ScoringRow]) -> String {
    let mut cols = Vec::new();

    cols.push("id BIGINT AUTO_INCREMENT PRIMARY KEY".to_string());
    cols.push("pid VARCHAR(64) NOT NULL".to_string());
    cols.push("timepoint VARCHAR(32) NOT NULL".to_string());
    cols.push("submitted_at DATETIME DEFAULT CURRENT_TIMESTAMP".to_string());

    for r in scoring_rows {
        match r.group_type.as_str() {
            "cpq_subscale" => {
                cols.push(format!("score_{} DECIMAL(5,2)", r.group.to_lowercase()));
            }
            "dass_severity" => {
                cols.push(format!("score_{} TINYINT", r.group.to_lowercase()));
                cols.push(format!("severity_{} VARCHAR(16)", r.group.to_lowercase()));
            }
            "pcptsd5" => {
                cols.push(format!("score_{} TINYINT", r.group.to_lowercase()));
                cols.push(format!("screen_{} VARCHAR(8)", r.group.to_lowercase()));
            }
            _ => {
                cols.push(format!(
                    "score_{} DECIMAL(5,2) /* unknown group_type: {} */",
                    r.group.to_lowercase(),
                    r.group_type
                ));
            }
        }
    }

    format!(
        "CREATE TABLE scores_{sid} (\n    {cols},\n    INDEX (pid),\n    INDEX (timepoint),\n    INDEX (submitted_at)\n);\n",
        sid = survey_id,
        cols = cols.join(",\n    ")
    )
}

fn build_scoring_schema_md(meta: &SurveyMeta, rows: &[ScoringRow]) -> String {
    let mut s = String::new();

    s.push_str(&format!("# Scoring Schema — {}\n\n", meta.title));
    s.push_str(&format!(
        "Survey ID: `{}`  \nVersion: `{}`\n\n",
        meta.id, meta.version
    ));
    s.push_str("This document describes all scoring algorithms applied to responses. ");
    s.push_str("It is generated automatically from `scoring.csv` by qforge ");
    s.push_str("and is intended for ethics review and methods documentation.\n\n");

    for r in rows {
        s.push_str(&format!("## {}\n\n", r.report_label));

        if !r.notes.trim().is_empty() {
            s.push_str(&format!("{}\n\n", r.notes.trim()));
        }

        s.push_str(&format!(
            "**Questions included:** {}\n\n",
            r.questions.replace('|', ", ")
        ));

        match r.operation.as_str() {
            "average" => {
                s.push_str("**Scoring:** Average of all included question scores.\n\n");
            }
            "sum_x2" => {
                s.push_str("**Scoring:** Sum of all included question scores, multiplied by 2.\n\n");
                // Build severity table from individual band columns
                let has_bands = !r.band_mild.trim().is_empty();
                if has_bands {
                    s.push_str("**Severity bands:**\n\n");
                    s.push_str(&format!(
                        "- **Normal:** 0 – {}\n",
                        r.band_mild.trim().parse::<i32>().unwrap_or(0) - 1
                    ));
                    if !r.band_mild.trim().is_empty() && !r.band_moderate.trim().is_empty() {
                        s.push_str(&format!(
                            "- **Mild:** {} – {}\n",
                            r.band_mild.trim(),
                            r.band_moderate.trim().parse::<i32>().unwrap_or(0) - 1
                        ));
                    }
                    if !r.band_moderate.trim().is_empty() && !r.band_severe.trim().is_empty() {
                        s.push_str(&format!(
                            "- **Moderate:** {} – {}\n",
                            r.band_moderate.trim(),
                            r.band_severe.trim().parse::<i32>().unwrap_or(0) - 1
                        ));
                    }
                    if !r.band_severe.trim().is_empty() && !r.band_extreme.trim().is_empty() {
                        s.push_str(&format!(
                            "- **Severe:** {} – {}\n",
                            r.band_severe.trim(),
                            r.band_extreme.trim().parse::<i32>().unwrap_or(0) - 1
                        ));
                    }
                    if !r.band_extreme.trim().is_empty() {
                        s.push_str(&format!(
                            "- **Extremely Severe:** {} and above\n",
                            r.band_extreme.trim()
                        ));
                    }
                    s.push('\n');
                }
            }
            "threshold_sum" => {
                s.push_str(&format!(
                    "**Scoring:** Sum of all included question scores. Screen **Positive** if sum ≥ {}.\n\n",
                    r.band_extreme.trim()
                ));
            }
            _ => {
                s.push_str(&format!("**Scoring operation:** {}\n\n", r.operation));
            }
        }
    }

    s
}

// ---------------- HTML template ----------------

fn default_template_html() -> String {
    r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <title>{{SURVEY_TITLE}}</title>
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <link rel="stylesheet" href="{{CSS_FILE}}">
  </head>
  <body>
    <main class="container">
      <h1>{{SURVEY_TITLE}}</h1>
      <progress value="{{PROGRESS}}" max="100"></progress>
      <form method="post" action="">
        <input type="hidden" name="session_id" value="{{SESSION_ID}}">
        <input type="hidden" name="pid" value="{{PID}}">
        {{QUESTION_HTML}}
        <button type="submit">Submit</button>
      </form>
    </main>
  </body>
</html>
"#
    .to_string()
}

fn render_full_questionnaire_html(
    template: &str,
    meta: &SurveyMeta,
    questions: &[QuestionToml],
) -> String {
    let mut question_html = String::new();
    for q in questions {
        question_html.push_str(&render_question_html(q));
        question_html.push('\n');
    }

    template
        .replace("{{SURVEY_TITLE}}", &meta.title)
        .replace("{{CSS_FILE}}", &meta.css_file)
        .replace("{{PROGRESS}}", "100")
        .replace("{{SESSION_ID}}", "{{SESSION_ID}}")
        .replace("{{PID}}", "{{PID}}")
        .replace("{{QUESTION_HTML}}", &question_html)
}

// ---------------- HTML snippets ----------------

fn render_question_html(q: &QuestionToml) -> String {
    match q.qtype.as_str() {
        "likert" => render_likert(q),
        "ss" => render_ss(q),
        "ms" => render_ms(q),
        "scale_0_10" => render_scale_0_10(q),
        "short" => render_short(q),
        "long" => render_long(q),
        "yn" => render_yn(q),
        "ynna" => render_ynna(q),
        "info" => format!(r#"<section class="info-block">{}</section>"#, q.text),
        "title" => format!(r#"<h3 class="section-title">{}</h3>"#, q.text),
        "divider" => "<hr>".to_string(),
        "intro_standalone" => render_intro_standalone(q),
        "intro_series" => render_intro_series(q),
        "submit_standalone" => render_submit_standalone(q),
        _ => format!("<!-- Unknown type for {} -->", q.id),
    }
}

fn render_intro_standalone(q: &QuestionToml) -> String {
    format!(
        r#"<section class="intro-standalone">
  {}
</section>"#,
        q.text
    )
}

fn render_intro_series(q: &QuestionToml) -> String {
    format!(
        r#"<section class="intro-series">
  {}
</section>"#,
        q.text
    )
}

fn render_submit_standalone(q: &QuestionToml) -> String {
    format!(
        r#"<section class="submit-standalone">
  {}
</section>"#,
        q.text
    )
}

fn render_likert(q: &QuestionToml) -> String {
    let mut blocks = String::new();
    for (i, choice) in q.choices.iter().enumerate() {
        blocks.push_str(&format!(
            r#"<label><input type="radio" name="{id}" value="{val}"> {choice}</label>"#,
            id = q.id,
            val = i,
            choice = choice
        ));
    }
    format!(
        r#"<section class="question-likert"><label>{text}</label><fieldset>{blocks}</fieldset></section>"#,
        text = q.text,
        blocks = blocks
    )
}

fn render_ss(q: &QuestionToml) -> String {
    let mut opts = String::new();
    for choice in &q.choices {
        opts.push_str(&format!(
            r#"<option value="{c}">{c}</option>"#,
            c = choice
        ));
    }
    format!(
        r#"<section class="question-ss"><label>{text}</label><select name="{id}">{opts}</select></section>"#,
        text = q.text,
        id = q.id,
        opts = opts
    )
}

fn render_ms(q: &QuestionToml) -> String {
    let mut blocks = String::new();
    for choice in &q.choices {
        blocks.push_str(&format!(
            r#"<label><input type="checkbox" name="{id}" value="{c}"> {c}</label>"#,
            id = q.id,
            c = choice
        ));
    }
    format!(
        r#"<section class="question-ms"><label>{text}</label><fieldset>{blocks}</fieldset></section>"#,
        text = q.text,
        blocks = blocks
    )
}

fn render_scale_0_10(q: &QuestionToml) -> String {
    let min_label = q.scale_min_label.clone().unwrap_or_default();
    let mid_label = q.scale_mid_label.clone().unwrap_or_default();
    let max_label = q.scale_max_label.clone().unwrap_or_default();

    let mut buttons = String::new();
    for v in 0..=10 {
        buttons.push_str(&format!(
            r#"<button type="button" class="scale-btn" data-value="{v}">{v}</button>"#,
            v = v
        ));
    }

    let container_id = format!("{}_container", q.id);

    format!(
r#"<section class="question-scale-0-10" id="{container_id}">
  <label>{text}</label>
  <div style="display:flex; justify-content:space-between; font-size:0.9rem;">
    <span>{min}</span><span>{mid}</span><span>{max}</span>
  </div>
  <div class="scale-buttons" style="display:flex; flex-wrap:wrap; gap:0.5rem; margin-top:0.5rem;">
    {buttons}
  </div>
  <input type="hidden" name="{id}" id="{id}_hidden">
  <script>
    (function() {{
      var container = document.getElementById('{container_id}');
      var hidden = document.getElementById('{id}_hidden');
      container.querySelectorAll('.scale-btn').forEach(function(btn) {{
        btn.addEventListener('click', function() {{
          hidden.value = btn.dataset.value;
          container.querySelectorAll('.scale-btn').forEach(function(b) {{
            b.classList.remove('contrast');
          }});
          btn.classList.add('contrast');
        }});
      }});
    }})();
  </script>
</section>"#,
        container_id = container_id,
        text = q.text,
        min = min_label,
        mid = mid_label,
        max = max_label,
        buttons = buttons,
        id = q.id
    )
}

fn render_short(q: &QuestionToml) -> String {
    format!(
        r#"<section class="question-short"><label>{text}<input type="text" name="{id}"></label></section>"#,
        text = q.text,
        id = q.id
    )
}

fn render_long(q: &QuestionToml) -> String {
    format!(
        r#"<section class="question-long"><label>{text}<textarea name="{id}" rows="4"></textarea></label></section>"#,
        text = q.text,
        id = q.id
    )
}

fn render_yn(q: &QuestionToml) -> String {
    format!(
r#"<section class="question-yn">
  <label>{text}</label>
  <fieldset>
    <label><input type="radio" name="{id}" value="yes"> Yes</label>
    <label><input type="radio" name="{id}" value="no"> No</label>
  </fieldset>
</section>"#,
        text = q.text,
        id = q.id
    )
}

fn render_ynna(q: &QuestionToml) -> String {
    format!(
r#"<section class="question-ynna">
  <label>{text}</label>
  <fieldset>
    <label><input type="radio" name="{id}" value="yes"> Yes</label>
    <label><input type="radio" name="{id}" value="no"> No</label>
    <label><input type="radio" name="{id}" value="na"> Not applicable</label>
  </fieldset>
</section>"#,
        text = q.text,
        id = q.id
    )
}

// ---------------- README.md builder ----------------

fn build_readme(meta: &SurveyMeta, questions: &[QuestionToml]) -> String {
    let mut s = String::new();

    s.push_str(&format!("# {}\n\n", meta.title));
    s.push_str(&format!("Survey ID: `{}`  \nVersion: `{}`\n\n", meta.id, meta.version));

    if !meta.description.trim().is_empty() {
        s.push_str("## Description\n\n");
        s.push_str(&meta.description);
        s.push_str("\n\n");
    }

    s.push_str("## Files generated by qforge\n\n");
    s.push_str("- `survey.toml` – canonical survey definition\n");
    s.push_str("- `scoring.toml` – scoring groups, reverse coding, flags\n");
    s.push_str("- `scoring_spec.toml` – notated scoring specs for generation and naming of each score flags\n");
    s.push_str("- `create_responses.sql` – MySQL schema for responses table\n");
    s.push_str("- `create_scores.sql` – MySQL schema for scores table\n");
    s.push_str("- `questionnaire.html` – rendered questionnaire (all questions)\n");
    s.push_str("- `scoring_schema.md` – Markdown documentation of all scoring algorithms\n");
    s.push_str("- `README.md` – this documentation\n\n");

    s.push_str("## Spreadsheet column cheatsheet\n\n");
    s.push_str("| Column | Required | Description | Example |\n");
    s.push_str("|--------|----------|-------------|---------|\n");
    s.push_str("| `id` | yes | Unique question ID | `dass_01` |\n");
    s.push_str("| `text` | yes | Question text or HTML | `I felt calm this week` |\n");
    s.push_str("| `type` | yes | Question type | `likert`, `scale_0_10`, `ss`, `ms`, `short`, `long`, `yn`, `ynna`, `info`, `title`, `divider`, `intro_standalone`, `intro_series`, `submit_standalone` |\n");
    s.push_str("| `choices` | optional | Pipe-separated options | `Never|Sometimes|Often|Always` |\n");
    s.push_str("| `direction` | optional | `normal` or `rev` | `rev` |\n");
    s.push_str("| `group` | optional | Scoring group name | `Calm`, `Prescence`, `Integration` |\n");
    s.push_str("| `direction_2` | optional | `normal` or `rev` | `rev` |\n");
    s.push_str("| `group_2` | optional |Secondary scoring group (e.g. DASS subscale) | `D` , 'A' , 'S' |\n");
    s.push_str("| `show_if` | optional | Branching condition | `dass_01 >= 3` |\n");
    s.push_str("| `scale_min_label` | optional | Label for 0 | `None` |\n");
    s.push_str("| `scale_mid_label` | optional | Label for 5 | `Moderate` |\n");
    s.push_str("| `scale_max_label` | optional | Label for 10 | `Extreme` |\n");
    s.push_str("| `value_map` | optional | Custom numeric coding | `0,1,2,3` |\n");
    s.push_str("| `flag` | optional | Flag name | `high_anxiety` |\n");
    s.push_str("| `flag_condition` | optional | Flag condition | `(dass_02 >= 3) AND (dass_04 >= 3)` |\n");
    s.push_str("| `notes` | optional | Free text, ignored by generator | `Clinician note` |\n\n");

    s.push_str("## Branching (`show_if`)\n\n");
    s.push_str("- The `show_if` column contains a simple condition, e.g. `dass_01 >= 3`.\n");
    s.push_str("- qforge copies this into `survey.toml`.\n");
    s.push_str("- The runtime binary evaluates it.\n\n");

    s.push_str("## Standalone vs series intro/submit rows\n\n");
    s.push_str("- Each instrument CSV may include:\n");
    s.push_str("  - `intro_standalone` – title of survey when run alone Next always goes to intro series\n");
    s.push_str("  - `intro_series` – intro when survey is part of a series\n");
    s.push_str("  - `submit_standalone` – submission page, in series use only on final survey\n\n");
    s.push_str("- These rows can contain full HTML.\n");
    s.push_str("- SQL schema does not create DB columns for these rows.\n");
    s.push_str("- The runtime shows whatever rows remain in the spreadsheet.\n\n");

    s.push_str("## Questions in this survey\n\n");
    for q in questions {
        s.push_str(&format!("- `{}` – `{}` ({})\n", q.id, q.text, q.qtype));
    }
    s.push('\n');

    s
}
