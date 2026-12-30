//! A Jupyter notebook's markdown and code cells. Outputs and attachments are
//! passed over as the JSON is read: they are base64 images and long tables.

use crate::index::{chunk, code};
use anyhow::{Context, Result, bail};
use serde::Deserialize;

pub const EXTENSION: &str = "ipynb";

#[derive(Deserialize)]
struct Notebook {
    #[serde(default)]
    cells: Vec<Cell>,
    /// Where nbformat 3 and older keep the cells.
    #[serde(default)]
    worksheets: Vec<Worksheet>,
}

#[derive(Deserialize)]
struct Worksheet {
    #[serde(default)]
    cells: Vec<Cell>,
}

#[derive(Deserialize)]
struct Cell {
    cell_type: String,
    /// nbformat 3 calls a code cell's source `input`.
    #[serde(default, alias = "input")]
    source: Source,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Source {
    Text(String),
    Lines(Vec<String>),
}

impl Default for Source {
    fn default() -> Self {
        Self::Lines(Vec::new())
    }
}

impl Cell {
    fn is_code(&self) -> bool {
        self.cell_type == "code"
    }

    /// A raw cell is input for a converter such as LaTeX, not reading matter.
    fn is_prose(&self) -> bool {
        matches!(self.cell_type.as_str(), "markdown" | "heading")
    }

    fn text(&self) -> String {
        match &self.source {
            Source::Text(text) => text.clone(),
            Source::Lines(lines) => lines.concat(),
        }
    }

    fn chunks(&self) -> Vec<String> {
        let chunks = if self.is_code() {
            code::chunk(&self.text())
        } else if self.is_prose() {
            chunk(&without_inline_images(&self.text()))
        } else {
            Vec::new()
        };
        chunks.into_iter().map(|(_, text)| text).collect()
    }
}

/// Colab writes a pasted image into the markdown, as one line of base64.
fn without_inline_images(markdown: &str) -> String {
    markdown
        .lines()
        .filter(|line| !line.contains(";base64,"))
        .flat_map(|line| [line, "\n"])
        .collect()
}

/// Numbered by cell from 1, counting every cell. Err for a notebook holding a
/// secret, which is left out as a code file is; not for one that only looks
/// generated or minified (pinned by
/// `tests::a_notebook_with_a_token_in_a_cell_is_refused`,
/// `tests::long_paragraphs_and_a_do_not_edit_note_do_not_refuse_a_notebook`).
pub fn chunks(bytes: &[u8]) -> Result<Vec<(usize, String)>> {
    let notebook: Notebook = serde_json::from_slice(bytes).context("not a notebook")?;
    let sheets = notebook.worksheets.into_iter().flat_map(|w| w.cells);
    let cells: Vec<Cell> = notebook.cells.into_iter().chain(sheets).collect();
    let written: Vec<String> = cells.iter().map(Cell::text).collect();
    if let Some(why) = code::unsafe_to_keep(&written.join("\n")) {
        bail!("{why}");
    }
    Ok(cells
        .iter()
        .enumerate()
        .flat_map(|(i, cell)| cell.chunks().into_iter().map(move |text| (i + 1, text)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(notebook: serde_json::Value) -> Result<Vec<(usize, String)>> {
        chunks(notebook.to_string().as_bytes())
    }

    fn cell(kind: &str, source: &str) -> serde_json::Value {
        json!({ "cell_type": kind, "metadata": {}, "source": source })
    }

    #[test]
    fn markdown_and_code_are_numbered_by_cell() {
        let got = read(json!({ "nbformat": 4, "cells": [
            cell("markdown", "# Churn by month"),
            cell("raw", "\\newpage"),
            { "cell_type": "code", "source": ["import pandas as pd\n", "df.plot()"] },
        ]}));
        assert_eq!(
            got.unwrap(),
            [
                (1, "# Churn by month\n".to_owned()),
                (3, "import pandas as pd\ndf.plot()\n".to_owned()),
            ]
        );
    }

    #[test]
    fn outputs_and_attachments_are_left_out() {
        let got = read(json!({ "cells": [
            {
                "cell_type": "code", "source": "df.plot()", "execution_count": 3,
                "outputs": [{ "output_type": "display_data",
                              "data": { "image/png": "iVBORw0KGgo", "text/plain": ["<Figure>"] } }],
            },
            {
                "cell_type": "markdown", "source": "The sales chart",
                "attachments": { "a.png": { "image/png": "iVBORw0KGgo" } },
            },
        ]}));
        assert_eq!(
            got.unwrap(),
            [
                (1, "df.plot()\n".to_owned()),
                (2, "The sales chart\n".to_owned())
            ]
        );
    }

    #[test]
    fn an_image_pasted_into_markdown_is_left_out() {
        let pasted = "Results\n[image1]: <data:image/png;base64,iVBORw0KGgo>\nare good";
        let got = read(json!({ "cells": [cell("markdown", pasted)] })).unwrap();
        assert_eq!(got, [(1, "Results\nare good\n".to_owned())]);
    }

    #[test]
    fn an_nbformat_3_notebook_reads_from_its_worksheets() {
        let got = read(json!({ "nbformat": 3, "worksheets": [{ "cells": [
            { "cell_type": "heading", "level": 1, "source": ["Sales"] },
            { "cell_type": "code", "input": ["total = 1"], "outputs": [] },
        ]}]}));
        assert_eq!(
            got.unwrap(),
            [(1, "Sales\n".to_owned()), (2, "total = 1\n".to_owned())]
        );
    }

    #[test]
    fn a_long_cells_chunks_share_its_number() {
        let long = "words and more words\n".repeat(200);
        let got = read(json!({ "cells": [cell("markdown", "Short"), cell("markdown", &long)] }));
        let cells: Vec<usize> = got.unwrap().into_iter().map(|(n, _)| n).collect();
        assert!(cells.len() > 2);
        assert_eq!(cells[0], 1);
        assert!(cells[1..].iter().all(|&n| n == 2));
    }

    #[test]
    fn a_notebook_with_a_token_in_a_cell_is_refused() {
        let token = format!("key = 'ghp_{}'", "a1".repeat(18));
        let err = read(json!({ "cells": [cell("markdown", "Setup"), cell("code", &token)] }));
        assert_eq!(err.unwrap_err().to_string(), "holds an API token");
    }

    #[test]
    fn long_paragraphs_and_a_do_not_edit_note_do_not_refuse_a_notebook() {
        let essay = "a sentence of the essay. ".repeat(200);
        let got = read(json!({ "cells": [
            cell("code", "# Do not edit this cell\nsetup()"),
            cell("markdown", &essay),
        ]}));
        assert!(got.unwrap().len() > 2);
    }

    #[test]
    fn a_token_only_in_an_output_does_not_refuse_the_notebook() {
        let token = format!("ghp_{}", "a1".repeat(18));
        let got = read(json!({ "cells": [{
            "cell_type": "code", "source": "login()",
            "outputs": [{ "output_type": "stream", "text": [token] }],
        }]}));
        assert_eq!(got.unwrap(), [(1, "login()\n".to_owned())]);
    }
}
