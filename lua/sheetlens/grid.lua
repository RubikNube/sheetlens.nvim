local api = vim.api
local M = {}
local selection = require("sheetlens.selection")
local ns = api.nvim_create_namespace("sheetlens")

function M.column(n)
  local label = ""
  while n > 0 do
    n = n - 1
    label = string.char(65 + n % 26) .. label
    n = math.floor(n / 26)
  end
  return label
end

function M.address(p)
  return M.column(p.col) .. p.row
end

local function fit(text, width, right)
  text = text:gsub("[\r\n\t]", " ")
  local len = vim.fn.strdisplaywidth(text)
  if len > width then
    local low, high = 0, math.min(vim.fn.strchars(text), width * 4)
    while low < high do
      local mid = math.ceil((low + high) / 2)
      if vim.fn.strdisplaywidth(vim.fn.strcharpart(text, 0, mid)) < width then
        low = mid
      else
        high = mid - 1
      end
    end
    text = vim.fn.strcharpart(text, 0, low) .. "…"
    len = vim.fn.strdisplaywidth(text)
  end
  local padding = string.rep(" ", math.max(0, width - len))
  return right and padding .. text or text .. padding
end

local function scroll(start, current, size)
  return math.max(current - size + 1, math.min(start, current))
end

-- Fetch a margin so ordinary cursor motion can reuse the previous range.
local function viewport(s, p, rows, cols)
  local v = s.viewport
  if
    not v
    or v.sheet ~= s.sheet
    or p.top < v.top
    or p.left < v.left
    or p.top + rows > v.top + v.rows
    or p.left + cols > v.left + v.cols
  then
    v = {
      sheet = s.sheet,
      top = math.max(1, p.top - 4),
      left = math.max(1, p.left - 2),
      rows = rows + 8,
      cols = cols + 4,
    }
    v.data = s.call("get_range", {
      addr = M.address({ row = v.top, col = v.left }),
      rows = v.rows,
      cols = v.cols,
    })
    s.viewport = v
  end
  return v.data
end

function M.draw(s)
  local buf = s.buf
  local win = vim.fn.bufwinid(buf)
  if win == -1 then
    return
  end
  local opts, p = s.config, s.positions[s.sheet]
  local grid = opts.grid
  local w = api.nvim_win_get_width(win)
  local height = api.nvim_win_get_height(win)
  local bar_visible = opts.formula_bar or s.anchor
  local header = grid.show_column_headers and 1 or 0
  local gutter = grid.show_row_numbers and 8 or 0
  local rows = math.max(1, height - header - (bar_visible and 1 or 0) - (opts.sheet_bar and 1 or 0))
  local width = math.max(2, math.min(grid.column_width, grid.max_column_width, w - gutter - 1))
  local cols = math.max(1, math.floor((w - gutter) / (width + 1)))
  p.top, p.left = scroll(p.top, p.row, rows), scroll(p.left, p.col, cols)
  rows, cols = math.min(rows, 1048577 - p.top), math.min(cols, 16385 - p.left)
  local range = viewport(s, p, rows, cols)
  local merged = {}
  for _, area in ipairs(range.merges) do
    local a, b = area[1], area[2]
    -- Direct jumps can enter a merge from beyond the previously loaded range.
    if
      p.row >= a[1]
      and p.row <= b[1]
      and p.col >= a[2]
      and p.col <= b[2]
      and (p.row ~= a[1] or p.col ~= a[2])
    then
      p.row, p.col = a[1], a[2]
      return M.draw(s)
    end
    local first, last = math.max(a[2], p.left), math.min(b[2], p.left + cols - 1)
    if first <= last then
      for row = math.max(p.top, a[1]), math.min(p.top + rows - 1, b[1]) do
        merged[row] = merged[row] or {}
        merged[row][first] = last
      end
    end
  end
  local active = s.call("get_cell")
  local cells, lines, spans = {}, {}, {}
  for _, cell in ipairs(range.cells) do
    cells[cell[1]] = cells[cell[1]] or {}
    cells[cell[1]][cell[2]] = cell
  end
  local function highlight(group, first, last)
    table.insert(spans, { group, #lines, first, last })
  end
  local area = s.anchor and selection.bounds(s) or s.yank
  local cursor
  for r = p.top - header, p.top + rows - 1 do
    local title = r < p.top
    local line = ""
    if gutter > 0 then
      line = fit(title and "" or tostring(r), gutter - 1, true) .. "│"
      highlight(r == p.row and "SheetLensAxis" or "SheetLensHeader", 0, #line)
    end
    local c = p.left
    while c < p.left + cols do
      local last = not title and merged[r] and merged[r][c] or c
      local size = width + (last - c) * (width + 1)
      local start = #line
      local cell = cells[r] and cells[r][c]
      local text = title and M.column(c) or (cell and cell[3] or "")
      line = line .. fit(text, size, cell and cell[4])
      if title then
        highlight(c == p.col and "SheetLensAxis" or "SheetLensHeader", start, #line)
      elseif
        area
        and area.sheet == s.sheet
        and r >= area.row
        and r <= area.bottom
        and last >= area.col
        and c <= area.right
      then
        highlight(s.anchor and "SheetLensSelection" or "SheetLensYank", start, #line)
        if r == p.row and c == p.col then
          cursor = { #lines + 1, start }
        end
      elseif r == p.row and c == p.col then
        cursor = { #lines + 1, start }
        if grid.highlight_active_cell then
          highlight("SheetLensCell", start, #line)
        end
      end
      line = line .. "│"
      c = last + 1
    end
    table.insert(lines, line)
  end
  if s.anchor then
    local last = M.address({ row = area.bottom, col = area.right })
    local label = (" SELECT  %s:%s   %d rows × %d columns   %d cells"):format(
      M.address(area),
      last,
      area.rows,
      area.cols,
      area.rows * area.cols
    )
    highlight("SheetLensFormula", 0, -1)
    table.insert(lines, fit(label, w, false))
  elseif opts.formula_bar then
    local bar = " " .. M.address(p) .. "  " .. active.raw
    if active.locked then
      bar = bar .. "  [" .. active.locked .. "]"
    end
    highlight("SheetLensFormula", 0, -1)
    table.insert(lines, fit(bar, w, false))
  end
  if opts.sheet_bar then
    local names = {}
    for i, name in ipairs(s.session.info.sheets) do
      names[i] = i == s.sheet and ("[" .. name .. "]") or name
    end
    local bar = " " .. table.concat(names, "  ") .. (range.dirty and "  [+]" or "")
    if vim.fn.strdisplaywidth(bar) > w then
      bar = " " .. names[s.sheet] .. "  " .. s.sheet .. "/" .. #names
    end
    highlight("SheetLensHeader", 0, -1)
    table.insert(lines, fit(bar, w, false))
  end

  vim.bo[buf].modifiable = true
  api.nvim_buf_set_lines(buf, 0, -1, false, lines)
  vim.bo[buf].modifiable = false
  vim.bo[buf].modified = range.dirty
  api.nvim_buf_clear_namespace(buf, ns, 0, -1)
  for _, span in ipairs(spans) do
    api.nvim_buf_set_extmark(
      buf,
      ns,
      span[2],
      span[3],
      { end_col = span[4] == -1 and #lines[span[2] + 1] or span[4], hl_group = span[1] }
    )
  end
  api.nvim_win_set_cursor(win, cursor)
  s.merges = range.merges
end

return M
