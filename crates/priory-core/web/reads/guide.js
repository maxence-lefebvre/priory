// The review guide's read: the guide at the diff's current head, or the newest one, marked stale.
// A read never starts a run. Another runner's task answers 404 with the runner's name.
export const guide = (task) => ({
  queryKey: ["review-guide", task],
  meta: {
    read: (api, signal) => api(`/api/tasks/${task}/guide`, signal).catch((error) => {
      if (error.status === 404) return { state: "none", reason: "the guide stays on the runner that holds this task: open the task in that runner's web view" };
      throw error;
    }),
  },
});
