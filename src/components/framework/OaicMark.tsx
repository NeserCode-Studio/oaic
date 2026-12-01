interface OaicMarkProps {
  className?: string;
}

export default function OaicMark({ className }: OaicMarkProps) {
  return (
    <svg
      viewBox="0 0 1024 1024"
      className={className}
      fill="none"
      aria-hidden="true"
      focusable="false"
    >
      <ellipse
        cx="470"
        cy="620"
        rx="88"
        ry="58"
        transform="rotate(-22 470 620)"
        fill="var(--primary)"
      />
      <path
        d="M 310 736
           C 432 834 626 838 740 738
           C 866 628 886 432 774 314
           C 670 204 500 190 382 276
           C 338 307 310 344 294 382
           C 368 420 432 466 486 520
           C 520 553 540 584 540 616"
        stroke="currentColor"
        strokeWidth="104"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
