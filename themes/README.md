# Shipped color schemes

The embedded catalog ships 59 variants in 15 families. Its palette role
mapping is ReMeow's adaptation of the upstream color constants. Accent and muted
colors that initially fail a 4.5:1 contrast ratio are moved towards black or
white until they pass. Primary backgrounds remain the upstream colors. ANSI
fallback roles use the terminal palette. Dracula Soft follows the upstream
20-point HSL desaturation of the relevant ANSI colors. One Dark follows the
seven styles of the OneDark.nvim port.

The original license notices accompany the catalog in `licenses/`.

| Family      | Variants                                                        | Palette source                                                                                                          | License    |
| ----------- | --------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- | ---------- |
| Catppuccin  | Latte, Frappé, Macchiato, Mocha                                 | [palette](https://github.com/catppuccin/palette/tree/07d02aa110ef9eb7e7427afca5c73ba9cf7f8ebd)                          | MIT        |
| Tokyo Night | Night, Storm, Moon, Day                                         | [Tokyo Night](https://github.com/folke/tokyonight.nvim/tree/590951094a8f0b422b17c45788500fd719de86aa)                   | Apache-2.0 |
| Gruvbox     | Dark and Light with Soft, Medium, Hard contrast                 | [Gruvbox.nvim](https://github.com/ellisonleao/gruvbox.nvim/tree/48262cda6a8a921b159c8ec3e21b48ccd870b7b2)               | MIT        |
| Rosé Pine   | Main, Moon, Dawn                                                | [Rosé Pine](https://github.com/rose-pine/neovim/tree/ff483051a47e27d84bdef47703538df1ed9f4a47)                          | MIT        |
| Nord        | Nord                                                            | [Nord](https://github.com/nordtheme/nord/tree/1cef71605416a222e57225b544540ce0fcec18d4)                                 | MIT        |
| Dracula     | Dracula, Soft                                                   | [Dracula VS Code](https://github.com/dracula/visual-studio-code/tree/b50e62e320906d5f57a8bf05fd6ddf23b890d6dd)          | MIT        |
| One Dark    | Dark, Darker, Cool, Deep, Warm, Warmer, Light                   | [OneDark.nvim](https://github.com/navarasu/onedark.nvim/tree/b011f0eb58f2ffb2d84dc10017e28f3adf6db5a3)                  | MIT        |
| Solarized   | Dark, Light                                                     | [Solarized](https://github.com/altercation/solarized/tree/62f656a02f93c5190a8753159e34b385588d5ff3)                     | MIT        |
| Everforest  | Dark and Light with Soft, Medium, Hard contrast                 | [Everforest](https://github.com/sainnhe/everforest/tree/755cfac99d7390ca5c23de120a5145267e73f496)                       | MIT        |
| Kanagawa    | Wave, Dragon, Lotus                                             | [Kanagawa.nvim](https://github.com/rebelot/kanagawa.nvim/tree/bb85e4bfc8d89b0e62c8fa53ccdd13d12e2f77b3)                 | MIT        |
| Nightfox    | Nightfox, Duskfox, Nordfox, Terafox, Carbonfox, Dayfox, Dawnfox | [Nightfox.nvim](https://github.com/EdenEast/nightfox.nvim/tree/4dacd3f0185a2227bdf3b6c0975a8f0bf87cac9a)                | MIT        |
| Ayu         | Dark, Mirage, Light                                             | [Ayu colors](https://github.com/ayu-theme/ayu-colors/tree/c6e86054896ef10c69ba899dc11fdad0e004d4d3)                     | MIT        |
| Melange     | Dark, Light                                                     | [Melange](https://github.com/savq/melange-nvim/tree/ce42f6b629beeaa00591ba73a77d3eeac4cf28ce)                           | MIT        |
| GitHub      | Dark, Dark Dimmed, Light, Dark and Light Colorblind             | [GitHub theme for Neovim](https://github.com/projekt0n/github-nvim-theme/tree/c106c9472154d6b2c74b74565616b877ae8ed31d) | MIT        |
| Zenbones    | Zenbones and Zenwritten, each Dark and Light                    | [Zenbones.nvim](https://github.com/zenbones-theme/zenbones.nvim/tree/8304d8df9b823ff11e103afa62f38c39f534abe6)          | MIT        |

The colorblind variants of GitHub show added code in blue and removed code in
orange. Ayu text colors with transparency are calculated on the editor background.
Material and Monokai Pro are not included: the Neovim sources of Material are under
the GPL, and the Monokai Pro palette belongs to a commercial product.

Use `:themes` to preview all shipped and configured variants. The command
`remeow config show` lists their stable IDs. See the [configuration
reference](../docs/configuration.md) to select a persistent default or add
another variant.
