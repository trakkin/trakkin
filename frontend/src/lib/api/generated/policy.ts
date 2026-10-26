export const policy = {
  onCreate: {
    completions: ["status", "completions"],
    dates: ["status", "dates"],
    membership: ["status", "membership"],
    notes: ["notes"],
    progress: ["progress", "status"],
    rating: ["rating", "status"],
    status: ["status"],
  },
  onDerive: {
    completions: ["completions"],
    dates: ["dates"],
    membership: ["membership"],
    notes: ["notes"],
    progress: ["progress", "status"],
    rating: ["rating"],
    status: ["status"],
  },
  progressCounting: "contiguous",
  resolvers: {
    completions: ["maximum", "precedence"],
    dates: ["precedence", "latest"],
    membership: [],
    notes: ["unanimous", "precedence"],
    progress: ["union", "precedence", "latest"],
    rating: ["precedence", "latest", "maximum", "unanimous"],
    status: ["precedence", "latest", "unanimous"],
  },
  routes: [
    {
      data: "notes",
      read: "note",
      write: "note",
    },
    {
      data: "membership",
      read: "membership",
      write: "membership",
    },
    {
      data: "progress",
      read: "completed",
      write: "completed",
    },
    {
      data: "progress",
      read: "completed",
      write: "progress",
    },
    {
      data: "progress",
      read: "progress",
      write: "progress",
    },
    {
      data: "rating",
      read: "rating",
      write: "rating",
    },
    {
      data: "status",
      read: "status",
      write: "status",
    },
    {
      data: "dates",
      read: "started",
      write: "started",
    },
    {
      data: "dates",
      read: "finished",
      write: "finished",
    },
    {
      data: "completions",
      read: "completions",
      write: "completions",
    },
  ],
  rules: {
    clearValues: false,
    createEntries: false,
    decreaseCompletions: false,
    deriveStatus: false,
    overwriteRatings: false,
    regressStatus: false,
    removeCompletion: false,
    startRepeats: false,
  },
  selections: [
    {
      data: "progress",
      resolver: "union",
    },
  ],
} as const;
