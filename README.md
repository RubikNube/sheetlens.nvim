# sheetlens.nvim

Open an existing Excel `.xlsx` workbook in Neovim, move between cells with
`hjkl`, and press Enter to edit. SheetLens uses a Lua grid and a Rust helper
that keeps one editing session per workbook.

## Install

Use a recent Neovim (tested on 0.13 on Linux) and stable Rust with Cargo.
For lazy.nvim, load the plugin at startup so it can handle the first workbook.

```lua
{
  "RubikNube/sheetlens.nvim",
  lazy = false,
  build = "cargo build --release --locked",
  opts = {},
}
```

To try a local checkout without changing your Neovim configuration, run these
commands from the repository root.

```sh
cargo build --release --locked
nvim --clean --cmd 'set runtimepath^=.' /path/to/budget.xlsx
```

Once installed, use `nvim budget.xlsx`, `:edit budget.xlsx` or
`:SheetLens budget.xlsx`. Ordinary ZIP archives still use Neovim's ZIP browser.

## Editing

| Keys or command | Action |
| --- | --- |
| `h j k l` | Select a cell. Counts work, e.g. `10j` |
| `gg G` | First cell in the first or last populated row |
| `0 $` | First or last populated cell in this row |
| Enter or `i` | Edit the selected value or formula |
| `c` | Replace the cell, starting with an empty editor |
| Enter / Escape in the editor | Accept / cancel |
| `dd` | Clear the current cell without changing the clipboard |
| `yy` / `p` | Copy the current cell / paste at the active cell |
| `v` or Ctrl-V | Start a rectangular selection, then move with `hjkl` |
| `y` / `p` / Escape in a selection | Copy / paste / cancel |
| `"+yy` / `"+p` | Use the system clipboard explicitly |
| `u` / Ctrl-R | Undo / redo, including across worksheets |
| `gS` in a selection | Sort rows by one column |
| `H L gs` | Previous sheet, next sheet or sheet picker |
| `/` and `n` | Find literal text on this sheet and repeat the search |
| `?` | Show configured keys |
| `:SheetLensGoto D42` | Jump to a cell, including a blank one |
| `:SheetLensSheets` | Choose a worksheet |
| `:SheetLensInfo` | Show the file, worksheets and full cell value |
| `:SheetLensReload[!]` | Reopen from disk. Add `!` to discard edits |
| `:w`, `:q`, `:q!` | Save all sheets, close or discard |

Type numbers, TRUE/FALSE, or a formula such as `=SUM(B2:B20)`. Enter
`2026-12-30` in a date-formatted cell. Prefix literal text with an apostrophe
(e.g. `'=B2`). Empty input clears the cell. Leading-zero identifiers and
numbers with more than 15 digits default to text.

The grid shows cached formula results when available. A leading `~` marks a
potentially stale result. The formula bar shows the underlying cell content.
SheetLens does not evaluate formulas or validate formula syntax. A save clears
ordinary formula caches and requests recalculation on the next open in Excel.

## Copy and paste

Try `v2j2ly` to copy a 3×3 rectangle. Move to the destination and press `p`.
One `u` undoes the entire paste. To fill a range, copy a single cell, select
the destination and press `p`. A multi-cell paste into a selection must match
its dimensions. Operations are limited to 100,000 cells. A blocked cell or
invalid range prevents the entire paste.

SheetLens follows Neovim’s `'clipboard'` setting. With `unnamedplus`, plain
`yy`, selection `y` and `p` use the system clipboard. You can also use
`"+y` on a selection, `"*` for the primary selection, or a named register
such as `"ayy` and `"ap`. If the configured provider is missing, ordinary
copy and paste fall back to an internal clipboard with a warning. Check
`:checkhealth vim.provider` if system clipboard access fails.

- Other apps receive full displayed values as tab-separated rows. Formulas
  export their cached result when available, even if stale, or their formula
  text when no result exists. The grid's stale marker is omitted.
- Within one Neovim session, SheetLens remembers the original types and
  formulas across workbooks while the register text matches the last copy.
  References stay unchanged and destination formatting is preserved.
- External text is parsed as tab-separated rows. Quote fields containing
  tabs or newlines and double any embedded quotes. Numbers, booleans and
  ISO dates are recognized. External formulas stay literal text. Empty fields
  clear cells, while an empty external clipboard leaves the sheet unchanged.

## Sort a selection

Select the full width of the records you want to keep together with `v` or
`Ctrl-v`. Press `gS` and choose a column, direction and whether to keep the
first selected row fixed. The first choices are the cursor column, ascending
order and sorting all rows. You can also use a command with the worksheet
column letter inside the selection.

- `:SheetLensSort B asc` sorts all selected rows by column B.
- `:SheetLensSort C desc header` keeps the first row fixed and sorts the
  remaining rows by column C, largest first.

Only values inside the rectangle move. Formatting stays at each address.
Equal keys keep their original order. Ascending order puts numbers and dates
first (using Excel serial values), followed by case-insensitive text, booleans
and errors. Blank cells come last in both directions.

The limit is 100,000 selected cells. Formulas, merged cells or protected
regions in the rows being sorted cancel the entire operation. A fixed header
can contain formulas. Cancellation or an error keeps the selection active.
Use `u` to undo the whole sort, `Ctrl-r` to redo it and `:w` to save.

## Saving and limitations

**Use copies for important workbooks while evaluating the plugin.** A write
applies cell edits to the XLSX archive, verifies the result, saves the previous
file as `budget.xlsx.bak` and atomically replaces the original. Each successful
write with edits replaces the previous backup. If the file changed on disk,
the write fails and your edits stay in memory. Keep the buffer open to recover
your edits. Reloading with `!` discards them. There is no crash recovery.

- Edit existing worksheets only. No structural changes, formatting editor,
  legacy XLS, macros or encrypted workbooks. Use regular local files.
- Styles and unrelated archive parts are preserved. The grid approximates
  common date, decimal and percent formats. It does not render charts,
  conditional formatting or rich text. Replacing rich text writes plain text.
- Only a merged range's top-left cell is editable. Protected worksheets,
  signed workbooks and detected shared, array or spill formula regions are
  guarded. Unsupported XML layouts can prevent opening or saving.
- Workbook data is parsed into sparse maps in memory. Only the visible grid is
  rendered. File limits are 256 MiB compressed, 512 MiB expanded and 128 MiB
  per parsed XML part. Large opens, searches and saves can pause Neovim.

## Configuration

Defaults work without setup. With lazy.nvim, put these options inside `opts`.
For a manual installation, call setup before opening a workbook.

```lua
require("sheetlens").setup({
  auto_open = true,
  backend = nil, -- defaults to target/release/sheetlens in this plugin
  backup = true,
  clipboard = { highlight_on_yank = true, highlight_duration = 200 }, -- milliseconds
  formula_bar = true,
  sheet_bar = true,
  grid = {
    column_width = 14,
    max_column_width = 40,
    show_row_numbers = true,
    show_column_headers = true,
    highlight_active_cell = true,
  },
  keymaps = {
    edit = "<CR>",
    clear = "dd",
    copy = "yy",
    paste = "p",
    sort = "gS",
    select = "v",
    select_block = "<C-v>",
    copy_selection = "y",
    cancel_selection = "<Esc>",
    next_sheet = "L",
    prev_sheet = "H",
    select_sheet = "gs",
  },
})
```

Set a mapping to `false` to disable it. See `:help sheetlens` for all names.
To opt out of automatic opening, set `auto_open = false` and use `:SheetLens`.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
python3 -m venv .venv
.venv/bin/python -m pip install openpyxl==3.1.5
.venv/bin/python tests/integration.py -v
```

The integration suite generates temporary workbooks and drives the debug
helper and headless Neovim. Set `SHEETLENS_BIN` to test a different build.
The recalculation check runs when `soffice` is available. Python and
LibreOffice are only used by tests.
