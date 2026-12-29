// The Claude plan's windows of the daemon's account, the one its runs use, against the factory's
// usage caps: read once, as a guide's press says what a run costs against them.
export const usage = () => ({
  queryKey: ["usage"],
  meta: { once: true, read: (api, signal) => api("/api/usage", signal) },
});
