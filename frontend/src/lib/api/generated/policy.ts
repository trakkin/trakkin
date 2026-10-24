export const policy = {
  onCreate: {
    progress: ["progress", "status"],
    rating: ["rating", "status"],
    status: ["status"],
  },
  onDerive: {
    progress: ["progress", "status"],
    rating: ["rating"],
    status: ["status"],
  },
  progressCounting: "contiguous",
  resolvers: {
    progress: ["union", "precedence", "latest"],
    rating: ["precedence", "latest", "maximum", "unanimous"],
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
      data: "rating",
      read: "rating",
      write: "rating",
    },
    {
      data: "status",
      read: "status",
      write: "status",
    },
  ],
  rules: {
    clearValues: false,
    createEntries: false,
    deriveStatus: false,
    overwriteRatings: false,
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
