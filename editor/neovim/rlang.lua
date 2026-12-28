-- Neovim LSP configuration for RLang (requires nvim-lspconfig)
vim.filetype.add({
  extension = {
    rl = "rlang",
  },
})

local lspconfig = require("lspconfig")
local configs = require("lspconfig.configs")

if not configs.rlang_lsp then
  configs.rlang_lsp = {
    default_config = {
      cmd = { "rlang-lsp" },
      filetypes = { "rlang" },
      root_dir = lspconfig.util.root_pattern("rlang.toml", ".git"),
      settings = {},
    },
  }
end

lspconfig.rlang_lsp.setup({})
