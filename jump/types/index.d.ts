// What the row above the prompt shows: where the view is among the stops.
export type JumpPosition = {
  // 1-based index of the stop at the top of the view; 0 when none is known.
  at: number
  // How many stops the conversation has.
  of: number
  // True after a jump, while plain Up and Down keep jumping.
  isJumping: boolean
}

declare module 'claude-code' {
  interface PluginState {
    jump: { position: JumpPosition }
  }
}
