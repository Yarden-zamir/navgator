# Pick something in the navgator app and go there. Needs the running app.
#
#   source navgator.zsh
#   bindkey '^T' navigate
navigate() {
  local dir
  dir="$(navgator pick "$BUFFER" </dev/null)" || { zle reset-prompt; return 0 }
  if [[ -d "$dir" ]]; then
    BUFFER="cd -- ${(q)dir}"
    zle accept-line
  else
    zle reset-prompt
  fi
}
zle -N navigate
