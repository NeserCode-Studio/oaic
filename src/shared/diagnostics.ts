export type LogLevel = "debug" | "info" | "warn" | "error";
export type RuntimeLogLevel = "trace" | LogLevel;

export interface LogSettings {
  level: LogLevel;
}

export interface LogQuery {
  level?: RuntimeLogLevel;
  target?: string;
  query?: string;
  limit?: number;
}

export interface LogEntry {
  timestamp: string;
  level: RuntimeLogLevel;
  target: string;
  message: string;
  correlationId: string | null;
  provider: string | null;
  endpoint: string | null;
  statusCode: number | null;
  errorCode: string | null;
}

export interface LogPage {
  entries: LogEntry[];
  scanned: number;
  truncated: boolean;
}
