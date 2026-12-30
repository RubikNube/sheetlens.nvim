-- Test without reading or overwriting the user's desktop clipboard.
local api = vim.api
local registers = {}
local function copy(reg)
  return function(lines, kind)
    registers[reg] = { lines, kind }
  end
end
local function paste(reg)
  return function()
    return registers[reg] or { { "" }, "v" }
  end
end
vim.g.clipboard = {
  name = "SheetLens test",
  copy = { ["+"] = copy("+"), ["*"] = copy("*") },
  paste = { ["+"] = paste("+"), ["*"] = paste("*") },
  cache_enabled = 0,
}
local function run()
  local function keys(s)
    api.nvim_feedkeys(api.nvim_replace_termcodes(s, true, false, true), "xt", false)
  end
  local function expect(text)
    local contents = table.concat(api.nvim_buf_get_lines(0, 0, -1, false), "\n")
    assert(contents:find(text, 1, true), text .. " missing from\n" .. contents)
  end
  local function marked(name)
    local ns = api.nvim_get_namespaces().sheetlens
    for _, mark in ipairs(api.nvim_buf_get_extmarks(0, ns, 0, -1, { details = true })) do
      if mark[4].hl_group == name then
        return true
      end
    end
    return false
  end
  local function read(reg)
    return table.concat(registers[reg][1], "\n")
  end
  local function external(text)
    registers["+"] = { vim.split(text, "\n", { plain = true }), "v" }
  end
  assert(vim.fn.has("clipboard") == 1)
  keys('"+yy')
  assert(read("+") == "München")
  keys('l"*yy')
  assert(read("*") == "10.00")
  keys('"ayyl"ap')
  expect("C1  10")
  keys("u")
  external("=1+1")
  keys('"+p')
  keys("i<Esc>")
  keys("u")
  vim.o.clipboard = "unnamedplus"
  keys("gg")
  keys("v2j2l")
  expect("A1:C3   3 rows × 3 columns   9 cells")
  assert(marked("SheetLensSelection"))
  keys("y")
  assert(read("+") == "München\t10.00\t=B1*2\n\t\t\n\t\t", vim.inspect(registers))
  assert(marked("SheetLensYank"))
  assert(vim.wait(1000, function()
    return not marked("SheetLensYank")
  end))
  keys("L")
  keys("p")
  expect("München")
  keys("2l")
  expect("C1  =B1*2")
  keys("u")
  assert(not vim.bo.modified)
  keys("<C-r>")
  assert(vim.bo.modified)
  keys("u")
  local restored = false
  vim.keymap.set("n", "<Esc>", function()
    restored = true
  end, { buffer = 0 })
  keys("<C-v>30j8l")
  expect("A1:I31")
  keys("<Esc>")
  assert(not marked("SheetLensSelection"))
  assert(not restored)
  keys("<Esc>")
  assert(restored)
  external("7")
  keys("v2k2hp")
  expect("G29  7")
  keys("2j2l")
  expect("I31  7")
  keys("u")
  assert(not vim.bo.modified)
  keys("Hggl")
  keys("yy")
  assert(read("+") == "10.00")
  keys("l")
  keys("yy")
  assert(read("+") == "=B1*2")
  -- A separate workbook starts another helper. The typed snapshot should survive.
  vim.cmd.edit(vim.fn.fnameescape(vim.env.SHEETLENS_OTHER))
  keys("L")
  keys("p")
  expect("A1  =B1*2")
  external("12\tTRUE\r\n=1+1\t2024-02-29")
  keys("lvjlp")
  expect("B1  12")
  keys("j")
  expect("B2  =1+1")
  vim.cmd.write()
end
local ok, err = xpcall(run, debug.traceback)
if not ok then
  io.stderr:write(err, "\n")
  vim.cmd("cquit 1")
end
vim.cmd("qa!")
