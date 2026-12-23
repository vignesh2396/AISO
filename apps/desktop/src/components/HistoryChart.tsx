import { useEffect, useRef } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";

export interface ChartPoint {
  ts: number;
  cpu: number | null;
  mem: number | null;
}

const HEIGHT = 190;

export function HistoryChart({ samples }: { samples: ChartPoint[] }) {
  const container = useRef<HTMLDivElement>(null);
  const chart = useRef<uPlot | null>(null);

  useEffect(() => {
    const element = container.current;
    if (!element) return;

    const options: uPlot.Options = {
      width: element.clientWidth,
      height: HEIGHT,
      series: [
        {},
        { label: "CPU %", stroke: "#4ade80", width: 2, scale: "%" },
        { label: "RAM %", stroke: "#60a5fa", width: 2, scale: "%" },
      ],
      axes: [
        { stroke: "#94a3b8", grid: { stroke: "#1e293b" }, ticks: { stroke: "#1e293b" } },
        {
          stroke: "#94a3b8",
          grid: { stroke: "#1e293b" },
          ticks: { stroke: "#1e293b" },
          scale: "%",
        },
      ],
      scales: {
        "%": {
          auto: true,
          range: (_u, _min, max) => [0, Math.max(100, max)],
        },
      },
      legend: { show: true },
    };

    chart.current = new uPlot(options, [[], [], []], element);

    const onResize = () => {
      chart.current?.setSize({ width: element.clientWidth, height: HEIGHT });
    };
    window.addEventListener("resize", onResize);

    return () => {
      window.removeEventListener("resize", onResize);
      chart.current?.destroy();
      chart.current = null;
    };
  }, []);

  useEffect(() => {
    if (!chart.current) return;
    const xs = samples.map((sample) => Math.round(sample.ts / 1000));
    const cpu = samples.map((sample) => sample.cpu);
    const mem = samples.map((sample) => sample.mem);
    chart.current.setData([xs, cpu, mem]);
  }, [samples]);

  return <div ref={container} className="chart" />;
}
