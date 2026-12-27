// What app.js holds of the review page: the load of its own code, page.js, with a place while it
// comes and a retry when it fails. Nothing loads it but an open review.
import { memo, useCallback, useEffect, useState } from "react";
import { loadDiffs, loadPage } from "../review.js";

export const ReviewLoad = memo(function ReviewLoad({ id }) {
  const [found, setFound] = useState({ Page: null, failed: false });
  const start = useCallback(() => {
    setFound({ Page: null, failed: false });
    let live = true;
    // The diff library loads beside the page, not after it: a failure here shows on each file instead.
    loadDiffs().catch(() => {});
    loadPage().then((module) => live && setFound({ Page: module.ReviewPage, failed: false }), () => live && setFound({ Page: null, failed: true }));
    return () => {
      live = false;
    };
  }, []);
  useEffect(start, [start]);
  const { Page, failed } = found;
  if (Page) return <Page id={id} />;
  if (failed) {
    const words = navigator.onLine === false ? "You are offline, and the review page has not loaded yet." : "The review page did not load.";
    return <div className="review"><p className="note pad fail" role="status">{`${words} `}<button type="button" className="ghost" onClick={start}>Retry</button></p></div>;
  }
  return <div className="review"><div className="dfwait pad" aria-busy="true" aria-label="Loading the review"><i /><i /><i /></div></div>;
});
