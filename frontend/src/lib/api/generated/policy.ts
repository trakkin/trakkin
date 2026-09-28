export const policy = {
  progressCounting: "contiguous",
  resolvers: {
    progress: ["union", "precedence", "latest"],
  },
  routes: [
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
  ],
  rules: {
    createEntries: false,
    removeCompletion: false,
  },
  selections: [
    {
      data: "progress",
      resolver: "union",
    },
  ],
} as const;
