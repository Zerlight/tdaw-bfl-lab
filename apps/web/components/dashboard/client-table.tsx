"use client";

import {
  createColumnHelper,
  flexRender,
  getCoreRowModel,
  getSortedRowModel,
  useReactTable,
  type SortingState,
} from "@tanstack/react-table";
import { useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Card, CardContent, CardHeader } from "@/components/ui/card";
import type { ClientDecision } from "@/lib/types";

const column = createColumnHelper<ClientDecision>();
const columns = [
  column.accessor("clientId", { header: "Client" }),
  column.accessor("malicious", {
    header: "Ground truth",
    cell: (context) => (
      <Badge>{context.getValue() ? "malicious" : "honest"}</Badge>
    ),
  }),
  column.accessor("attack", { header: "Attack" }),
  column.accessor("accepted", {
    header: "Decision",
    cell: (context) => (
      <Badge>{context.getValue() ? "accepted" : "rejected"}</Badge>
    ),
  }),
  column.accessor("anomaly", {
    header: "Anomaly",
    cell: (context) => context.getValue().toFixed(3),
  }),
  column.accessor("innovation", {
    header: "Δ anomaly",
    cell: (context) => context.getValue().toFixed(3),
  }),
  column.accessor("trust", {
    header: "Trust",
    cell: (context) => context.getValue().toFixed(3),
  }),
  column.accessor("weight", {
    header: "Weight",
    cell: (context) => context.getValue().toFixed(3),
  }),
  column.accessor("validationDelta", {
    header: "Δ val loss",
    cell: (context) => context.getValue().toFixed(3),
  }),
];

export function ClientTable({ clients }: { clients: ClientDecision[] }) {
  const [sorting, setSorting] = useState<SortingState>([
    { id: "anomaly", desc: true },
  ]);
  // eslint-disable-next-line react-hooks/incompatible-library -- TanStack Table exposes unstable callbacks by design, and the table instance stays inside this component.
  const table = useReactTable({
    data: clients,
    columns,
    state: { sorting },
    onSortingChange: setSorting,
    getCoreRowModel: getCoreRowModel(),
    getSortedRowModel: getSortedRowModel(),
  });

  return (
    <Card>
      <CardHeader>
        <div className="header-row">
          <h2 className="card-title">Per-client decision evidence</h2>
          <Badge>TanStack Table only</Badge>
        </div>
      </CardHeader>
      <CardContent>
        <div className="table-wrap">
          <table>
            <thead>
              {table.getHeaderGroups().map((headerGroup) => (
                <tr key={headerGroup.id}>
                  {headerGroup.headers.map((header) => (
                    <th key={header.id}>
                      {header.isPlaceholder ? null : (
                        <button
                          type="button"
                          onClick={header.column.getToggleSortingHandler()}
                          style={{
                            border: 0,
                            background: "transparent",
                            padding: 0,
                            cursor: "pointer",
                          }}
                        >
                          {flexRender(
                            header.column.columnDef.header,
                            header.getContext(),
                          )}
                          {header.column.getIsSorted() === "asc"
                            ? " ↑"
                            : header.column.getIsSorted() === "desc"
                              ? " ↓"
                              : ""}
                        </button>
                      )}
                    </th>
                  ))}
                </tr>
              ))}
            </thead>
            <tbody>
              {table.getRowModel().rows.map((row) => (
                <tr key={row.id}>
                  {row.getVisibleCells().map((cell) => (
                    <td key={cell.id}>
                      {flexRender(
                        cell.column.columnDef.cell,
                        cell.getContext(),
                      )}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </CardContent>
    </Card>
  );
}
