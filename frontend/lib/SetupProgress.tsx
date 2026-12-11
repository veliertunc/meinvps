import { SETUP_STEPS, type Website } from "@/lib/api";

/** Step-by-step view of a website's setup job. */
export default function SetupProgress({ site }: { site: Website }) {
  const skipped = (id: string) =>
    (id === "registering_domain" && site.domain_provider === "external") ||
    ((id === "installing_webserver" || id === "deploying_content") && site.stack === "app");

  const failed = site.status === "error";
  const pointer = failed ? site.failed_step : site.status;
  const currentIdx = SETUP_STEPS.findIndex((s) => s.id === pointer);

  return (
    <ol className="steps">
      {SETUP_STEPS.map((step, i) => {
        let cls = "";
        let mark: string = String(i + 1);
        if (skipped(step.id)) {
          cls = "skipped";
          mark = "–";
        } else if (site.status === "live" || (currentIdx >= 0 && i < currentIdx)) {
          cls = "done";
          mark = "✓";
        } else if (i === currentIdx) {
          cls = failed ? "failed" : "current";
          mark = failed ? "!" : mark;
        }
        return (
          <li key={step.id} className={cls}>
            <span className="dot">{mark}</span>
            <span>{step.label}</span>
          </li>
        );
      })}
    </ol>
  );
}
