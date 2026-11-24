export type Index = {
  /** Shortcodes of the registered projects. */
  codes: string[]
  /** Question id to its project's shortcode. */
  questions: Record<string, string>
}

export type Mention = { id: string; url: string; title: string; status: string }

declare module 'claude-code' {
  interface PluginState {
    'ticket-links': { index: Shaped<Index>; mentions: Shaped<Mention[]> }
  }
}
