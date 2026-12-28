use crate::DbError;
use crate::store::{BoardExportItem, CollectionExportAsset, MemexDb};
use memex_types::{AssetKind, BoardSummary, CollectionSummary, ExportMarkdownResult};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_OCR_EXCERPT_CHARS: usize = 4_000;

/// Formats a Unix timestamp (seconds) as `YYYY-MM-DD` (UTC) using Howard Hinnant's
/// civil-from-days algorithm with zero extra dependencies.
pub fn format_utc_date(unix_secs: u64) -> String {
    let z = (unix_secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}

fn current_utc_date() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format_utc_date(secs)
}

pub fn encode_local_file_uri(abs_path: &str) -> String {
    let forward = abs_path.replace('\\', "/");
    let stripped = forward.trim_start_matches('/');
    let mut encoded = String::with_capacity(stripped.len() + 32);
    for b in stripped.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b':' | b'-' | b'_' | b'.') {
            encoded.push(b as char);
        } else {
            let _ = write!(&mut encoded, "%{b:02X}");
        }
    }
    format!("file:///{encoded}")
}

fn kind_label(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Image => "Image",
        AssetKind::Pdf => "PDF",
        AssetKind::Text => "Note",
    }
}

fn escape_md_link_label(label: &str) -> String {
    label.replace('[', "\\[").replace(']', "\\]")
}

fn write_blockquote(out: &mut String, text: &str, max_chars: Option<usize>) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let truncated;
    let slice = match max_chars {
        Some(limit) if trimmed.chars().count() > limit => {
            let mut s: String = trimmed.chars().take(limit).collect();
            s.push('…');
            truncated = s;
            truncated.as_str()
        }
        _ => trimmed,
    };
    for line in slice.lines() {
        if line.is_empty() {
            out.push_str(">\n");
        } else {
            let _ = writeln!(out, "> {line}");
        }
    }
}

pub fn render_board_markdown(
    board: &BoardSummary,
    items: &[BoardExportItem],
    date_str: &str,
) -> String {
    let mut out = String::with_capacity(512 + items.len() * 256);
    let _ = writeln!(out, "# {}\n", board.name);
    let _ = writeln!(out, "- **Type:** Fovea Spatial Board");
    let _ = writeln!(out, "- **Exported:** {date_str} (UTC)");
    let _ = writeln!(out, "- **Items:** {}", items.len());
    let _ = writeln!(
        out,
        "- **Zero-Lock-In:** Original local files are referenced in place and never duplicated.\n"
    );

    if items.is_empty() {
        out.push_str("*This board currently has no cards.*\n");
        return out;
    }

    for (idx, item) in items.iter().enumerate() {
        out.push_str("---\n\n");
        if item.kind == AssetKind::Pdf {
            let page = item.unit_index + 1;
            match item.page_count {
                Some(total) => {
                    let _ = writeln!(
                        out,
                        "## {}. {} — Page {}/{}\n",
                        idx + 1,
                        item.title,
                        page,
                        total
                    );
                }
                None => {
                    let _ = writeln!(out, "## {}. {} — Page {}\n", idx + 1, item.title, page);
                }
            }
        } else {
            let _ = writeln!(out, "## {}. {}\n", idx + 1, item.title);
        }

        let _ = writeln!(out, "- **Kind:** {}", kind_label(item.kind));
        let _ = writeln!(out, "- **Original path:** `{}`", item.abs_path);
        let _ = writeln!(
            out,
            "- **Local link:** [{}]({})",
            escape_md_link_label(&item.title),
            encode_local_file_uri(&item.abs_path)
        );
        out.push('\n');

        if let Some(note) = item.note.as_deref()
            && !note.trim().is_empty()
        {
            out.push_str("### Note\n\n");
            write_blockquote(&mut out, note, None);
            out.push('\n');
        }

        if !item.extracted_text.trim().is_empty() {
            out.push_str("### OCR / Extracted text\n\n");
            write_blockquote(&mut out, &item.extracted_text, Some(MAX_OCR_EXCERPT_CHARS));
            out.push('\n');
        }
    }

    out
}

pub fn render_collection_markdown(
    collection: &CollectionSummary,
    assets: &[CollectionExportAsset],
    date_str: &str,
) -> String {
    let mut out = String::with_capacity(512 + assets.len() * 256);
    let _ = writeln!(out, "# {}\n", collection.name);
    let _ = writeln!(out, "- **Type:** Fovea Collection");
    let _ = writeln!(out, "- **Exported:** {date_str} (UTC)");
    let _ = writeln!(out, "- **Items:** {}", assets.len());
    let _ = writeln!(
        out,
        "- **Zero-Lock-In:** Original local files are referenced in place and never duplicated.\n"
    );

    if assets.is_empty() {
        out.push_str("*This collection currently has no items.*\n");
        return out;
    }

    for (idx, asset) in assets.iter().enumerate() {
        out.push_str("---\n\n");
        let _ = writeln!(out, "## {}. {}\n", idx + 1, asset.title);
        let _ = writeln!(out, "- **Kind:** {}", kind_label(asset.kind));
        let _ = writeln!(out, "- **Original path:** `{}`", asset.abs_path);
        let _ = writeln!(
            out,
            "- **Local link:** [{}]({})",
            escape_md_link_label(&asset.title),
            encode_local_file_uri(&asset.abs_path)
        );
        out.push('\n');

        let mut notes: Vec<(&str, &str)> = Vec::new();
        for unit in &asset.units {
            for (board_name, note) in &unit.board_notes {
                notes.push((board_name.as_str(), note.as_str()));
            }
        }
        if !notes.is_empty() {
            out.push_str("### Notes\n\n");
            for (board_name, note) in notes {
                let first_line = format!("**[{board_name}]** {note}");
                write_blockquote(&mut out, &first_line, None);
            }
            out.push('\n');
        }

        let units_with_text: Vec<_> = asset
            .units
            .iter()
            .filter(|u| !u.extracted_text.trim().is_empty())
            .collect();
        if !units_with_text.is_empty() {
            out.push_str("### OCR / Extracted text\n\n");
            if asset.kind == AssetKind::Pdf && asset.units.len() > 1 {
                for unit in units_with_text {
                    let _ = writeln!(out, "#### Page {}\n", unit.unit_index + 1);
                    write_blockquote(&mut out, &unit.extracted_text, Some(MAX_OCR_EXCERPT_CHARS));
                    out.push('\n');
                }
            } else {
                write_blockquote(
                    &mut out,
                    &units_with_text[0].extracted_text,
                    Some(MAX_OCR_EXCERPT_CHARS),
                );
                out.push('\n');
            }
        }
    }

    out
}

impl MemexDb {
    pub fn export_board_markdown(
        &self,
        board_id: i64,
        target_path: &Path,
    ) -> Result<ExportMarkdownResult, DbError> {
        if target_path.as_os_str().is_empty() {
            return Err(DbError::Integrity("target path cannot be empty".into()));
        }
        let Some((board, items)) = self.get_board_export_items(board_id)? else {
            return Err(DbError::Integrity("board not found".into()));
        };
        let markdown = render_board_markdown(&board, &items, &current_utc_date());
        let bytes = markdown.as_bytes();
        fs::write(target_path, bytes)?;
        Ok(ExportMarkdownResult {
            target_path: target_path.to_string_lossy().to_string(),
            item_count: items.len() as u32,
            bytes_written: bytes.len() as u64,
        })
    }

    pub fn export_collection_markdown(
        &self,
        collection_id: i64,
        target_path: &Path,
    ) -> Result<ExportMarkdownResult, DbError> {
        if target_path.as_os_str().is_empty() {
            return Err(DbError::Integrity("target path cannot be empty".into()));
        }
        let Some((collection, assets)) = self.get_collection_export_items(collection_id)? else {
            return Err(DbError::Integrity("folder not found".into()));
        };
        let markdown = render_collection_markdown(&collection, &assets, &current_utc_date());
        let bytes = markdown.as_bytes();
        fs::write(target_path, bytes)?;
        Ok(ExportMarkdownResult {
            target_path: target_path.to_string_lossy().to_string(),
            item_count: assets.len() as u32,
            bytes_written: bytes.len() as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{AssetInput, CommitUnitInput, DEFAULT_SPACE_ID, ReconcileOutcome};
    use memex_types::CollectionColor;
    use tempfile::tempdir;

    #[test]
    fn format_utc_date_handles_epoch_leap_year_and_modern_dates() {
        assert_eq!(format_utc_date(0), "1970-01-01");
        assert_eq!(format_utc_date(1_709_164_800), "2024-02-29");
        assert_eq!(format_utc_date(1_709_251_200), "2024-03-01");
        assert_eq!(format_utc_date(1_798_329_600), "2026-12-27");
    }

    #[test]
    fn export_board_markdown_writes_structured_md_without_copying_originals()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let data_dir = tmp.path().join("data");
        let src_dir = tmp.path().join("user_src");
        let out_dir = tmp.path().join("out");
        fs::create_dir_all(&src_dir)?;
        fs::create_dir_all(&out_dir)?;

        let img_path = src_dir.join("diagrama diseño.png");
        fs::write(&img_path, b"orig-img")?;

        let db = MemexDb::open(&data_dir)?;
        let root_id = db.register_root(&src_dir)?;
        let ReconcileOutcome::NeedsIngest { asset_id: a_img } =
            db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "diagrama diseño.png".into(),
                kind: AssetKind::Image,
                volume_serial: 1,
                file_id_128: [1u8; 16],
                size_bytes: 8,
                mtime_ns: 100,
                blake3_hash: [1u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        let u_img = db.commit_indexed_units(
            a_img,
            Some(800),
            Some(600),
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: "Arquitectura SQLite WAL\nDirectML fallback".into(),
                thumb_key: None,
                vec_int8: None,
            }],
        )?[0];

        let ReconcileOutcome::NeedsIngest { asset_id: a_pdf } =
            db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "spec.pdf".into(),
                kind: AssetKind::Pdf,
                volume_serial: 1,
                file_id_128: [2u8; 16],
                size_bytes: 100,
                mtime_ns: 101,
                blake3_hash: [2u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        let u_pdf_p2 = db.commit_indexed_units(
            a_pdf,
            None,
            None,
            Some(3),
            None,
            DEFAULT_SPACE_ID,
            &[
                CommitUnitInput {
                    unit_index: 0,
                    extracted_text: "Cover page".into(),
                    thumb_key: None,
                    vec_int8: None,
                },
                CommitUnitInput {
                    unit_index: 1,
                    extracted_text: "Vector pipeline figure".into(),
                    thumb_key: None,
                    vec_int8: None,
                },
            ],
        )?[1];

        let board = db.create_board("Sprint Review", 10)?;
        // Place pdf second visually (y = 200) and image first (y = 0).
        db.add_board_node(
            board.id,
            u_pdf_p2,
            0.0,
            200.0,
            260.0,
            210.0,
            Some("Check figure"),
            11,
        )?;
        db.add_board_node(
            board.id,
            u_img,
            0.0,
            0.0,
            260.0,
            210.0,
            Some("Key reference"),
            12,
        )?;

        let out_md = out_dir.join("sprint.md");
        let res = db.export_board_markdown(board.id, &out_md)?;
        assert_eq!(res.item_count, 2);
        assert!(res.bytes_written > 0);
        assert_eq!(
            fs::read_dir(&out_dir)?.count(),
            1,
            "only the markdown file must be written"
        );

        let content = fs::read_to_string(&out_md)?;
        assert!(content.starts_with("# Sprint Review\n"));
        assert!(content.contains("- **Exported:** "));
        assert!(content.contains("Zero-Lock-In"));
        assert!(content.contains(&img_path.to_string_lossy().to_string()));
        assert!(content.contains("Key reference"));
        assert!(content.contains("Arquitectura SQLite WAL"));
        assert!(content.contains("spec.pdf — Page 2/3"));
        assert!(content.contains("Check figure"));
        // Verify visual top-to-bottom ordering.
        assert!(content.find("diagrama diseño.png").unwrap() < content.find("spec.pdf").unwrap());

        // Missing board returns error and creates no file.
        let missing_md = out_dir.join("missing.md");
        assert!(db.export_board_markdown(999_999, &missing_md).is_err());
        assert!(!missing_md.exists());
        Ok(())
    }

    #[test]
    fn export_collection_markdown_handles_images_pdfs_and_board_notes()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let data_dir = tmp.path().join("data");
        let src_dir = tmp.path().join("src");
        let out_dir = tmp.path().join("out");
        fs::create_dir_all(&src_dir)?;
        fs::create_dir_all(&out_dir)?;

        let db = MemexDb::open(&data_dir)?;
        let root_id = db.register_root(&src_dir)?;
        let ReconcileOutcome::NeedsIngest { asset_id: a_pdf } =
            db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "manual.pdf".into(),
                kind: AssetKind::Pdf,
                volume_serial: 1,
                file_id_128: [5u8; 16],
                size_bytes: 512,
                mtime_ns: 1,
                blake3_hash: [5u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        let pdf_units = db.commit_indexed_units(
            a_pdf,
            None,
            None,
            Some(2),
            None,
            DEFAULT_SPACE_ID,
            &[
                CommitUnitInput {
                    unit_index: 0,
                    extracted_text: "Introduction text".into(),
                    thumb_key: None,
                    vec_int8: None,
                },
                CommitUnitInput {
                    unit_index: 1,
                    extracted_text: "Appendix metrics".into(),
                    thumb_key: None,
                    vec_int8: None,
                },
            ],
        )?;

        let col = db.create_collection("Research", CollectionColor::Cobalt, 10)?;
        db.assign_assets_to_collection(col.id, &[a_pdf], 11)?;
        let board = db.create_board("Notes Board", 12)?;
        db.add_board_node(
            board.id,
            pdf_units[1],
            0.0,
            0.0,
            260.0,
            210.0,
            Some("Important benchmark table"),
            13,
        )?;

        let out_md = out_dir.join("research.md");
        let res = db.export_collection_markdown(col.id, &out_md)?;
        assert_eq!(res.item_count, 1);
        let content = fs::read_to_string(&out_md)?;
        assert!(content.starts_with("# Research\n"));
        assert!(content.contains("#### Page 1"));
        assert!(content.contains("Introduction text"));
        assert!(content.contains("#### Page 2"));
        assert!(content.contains("Appendix metrics"));
        assert!(content.contains("**[Notes Board]** Important benchmark table"));
        assert!(content.contains("file:///"));
        Ok(())
    }
}
