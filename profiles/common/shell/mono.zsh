# Colores de la shell con la paleta de la barra (solo sesión i3).
# ~/.zshrc lo carga si XDG_SESSION_TYPE=x11. Usa mono-dark.zsh o mono-light.zsh
# según ~/.local/state/theme-mono/mode, que escribe `theme-mono dark|light`
# (lo llama aylur-shell al cambiar de tema). Antes de cada prompt revisa el modo,
# así que las terminales abiertas cambian en el siguiente prompt.

# mono-*.zsh asigna ZSH_HIGHLIGHT_STYLES[...]: sin zsh-syntax-highlighting
# cargado todavía no sería un array asociativo y la asignación fallaría.
typeset -gA ZSH_HIGHLIGHT_STYLES
typeset -g _mono_dir=${${(%):-%x}:A:h}
typeset -g _mono_state=${XDG_STATE_HOME:-$HOME/.local/state}/theme-mono/mode
typeset -g _mono_mode=
# Original body of p10k's git formatter, patched per mode from this copy.
(( $+functions[my_git_formatter] )) && typeset -g _mono_gitfmt=${functions[my_git_formatter]}

_mono_apply() {
  local m=dark
  [[ -r $_mono_state ]] && m=$(<$_mono_state)
  [[ $m == light ]] || m=dark
  [[ $m == $_mono_mode ]] && return
  _mono_mode=$m
  source $_mono_dir/mono-$m.zsh
  (( $+functions[p10k] )) && p10k reload
}

_mono_apply
# First in precmd so p10k builds the prompt with the new colours.
precmd_functions=(_mono_apply ${precmd_functions:#_mono_apply})
