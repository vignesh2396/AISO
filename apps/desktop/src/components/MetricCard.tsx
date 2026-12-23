interface Props {
  title: string;
  value: string;
  hint?: string;
}

export function MetricCard({ title, value, hint }: Props) {
  return (
    <div className="card">
      <span className="card-title">{title}</span>
      <span className="card-value">{value}</span>
      {hint && <span className="card-hint">{hint}</span>}
    </div>
  );
}
