export const policy = {
  onCreate: {
    progress: ["progress", "status"],
    status: ["status"],
  },
  onDerive: {
    progress: ["progress", "status"],
    status: ["status"],
  },
  progressCounting: "contiguous",
  resolvers: {
    progress: ["union", "precedence", "latest"],
    status: ["precedence", "latest", "unanimous"],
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
    {
      data: "status",
      read: "status",
      write: "status",
    },
  ],
  rules: {
    createEntries: false,
    deriveStatus: false,
    regressStatus: false,
    removeCompletion: false,
  },
  selections: [
    {
      data: "progress",
      resolver: "union",
    },
  ],
} as const;
