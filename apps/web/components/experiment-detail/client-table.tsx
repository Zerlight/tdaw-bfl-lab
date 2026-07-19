"use client";

import {
  createColumnHelper,
  flexRender,
  getCoreRowModel,
  getFilteredRowModel,
  getSortedRowModel,
  useReactTable,
  type SortingState,
  type VisibilityState,
} from "@tanstack/react-table";
import {
  ArrowDown,
  ArrowUp,
  Check,
  CircleHelp,
  Columns3,
  Search,
  ShieldAlert,
} from "lucide-react";
import { useMemo, useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Field, FieldLabel } from "@/components/ui/field";
import { Fieldset, FieldsetLegend } from "@/components/ui/fieldset";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupInput,
} from "@/components/ui/input-group";
import {
  Popover,
  PopoverContent,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Separator } from "@/components/ui/separator";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type { ClientDecision } from "@/lib/types";
import { formatScalar } from "./formatters";

const column = createColumnHelper<ClientDecision>();

const columnNames: Record<string, string> = {
  accepted: "Decision",
  anomaly_score: "Anomaly",
  anomaly_innovation: "Innovation",
  client_id: "Client",
  cosine: "Cosine",
  ground_truth: "Simulator truth",
  l2_norm: "Norm",
  reason_codes: "Reasons",
  round: "Round",
  sample_count: "Samples",
  sign_agreement: "Sign agreement",
  trust: "Trust",
  validation_loss_delta: "Validation Δ",
  weight: "Normalized weight",
};

const metricHelp: Record<string, string> = {
  anomaly_score:
    "Current bounded anomaly score. Larger values are more unusual; attack labels are never detector inputs.",
  anomaly_innovation:
    "Change from the client’s recent anomaly history. Positive values mean deterioration.",
  trust:
    "History-aware confidence after fast penalties and deliberately slower recovery.",
  weight:
    "Normalized aggregation contribution. An em dash means this aggregator does not define per-client weights.",
};

function numericCell(value: number | null | undefined, digits = 3) {
  return (
    <span className="font-mono tabular-nums">
      {formatScalar(value, digits)}
    </span>
  );
}

function MetricHelp({ columnId }: { columnId: string }) {
  const explanation = metricHelp[columnId];
  if (!explanation) return null;

  return (
    <Tooltip>
      <TooltipTrigger
        aria-label={`Explain ${columnNames[columnId]}`}
        render={<Button size="icon-xs" variant="ghost" />}
      >
        <CircleHelp aria-hidden="true" data-icon="inline-start" />
      </TooltipTrigger>
      <TooltipContent className="max-w-64">{explanation}</TooltipContent>
    </Tooltip>
  );
}

export function ClientTable({
  clients,
  onSelect,
  round,
  selectedClientId,
}: {
  clients: ClientDecision[];
  onSelect: (clientId: string) => void;
  round: number;
  selectedClientId: string | null;
}) {
  const [sorting, setSorting] = useState<SortingState>([
    { desc: false, id: "accepted" },
    { desc: true, id: "anomaly_score" },
  ]);
  const [columnVisibility, setColumnVisibility] = useState<VisibilityState>({});
  const [filter, setFilter] = useState("");

  const columns = useMemo(
    () => [
      column.accessor("client_id", {
        cell: ({ getValue }) => (
          <Button
            aria-controls="client-inspector"
            onClick={(event) => {
              event.stopPropagation();
              onSelect(getValue());
            }}
            size="xs"
            variant="link"
          >
            {getValue()}
          </Button>
        ),
        enableHiding: false,
        header: "Client",
      }),
      column.accessor("sample_count", { header: "Samples" }),
      column.display({
        cell: () => <span className="font-mono tabular-nums">{round}</span>,
        header: "Round",
        id: "round",
      }),
      column.accessor("is_malicious_ground_truth", {
        cell: ({ row }) => {
          const client = row.original;
          if (client.is_malicious_ground_truth) {
            return (
              <Badge variant="error">
                {client.attack_type_ground_truth.replaceAll("_", " ")}
              </Badge>
            );
          }
          return (
            <Badge
              title={
                client.is_configured_malicious_client
                  ? "Configured attacker, currently inactive"
                  : undefined
              }
              variant="outline"
            >
              {client.is_configured_malicious_client ? "honest now" : "honest"}
            </Badge>
          );
        },
        header: "Simulator truth",
        id: "ground_truth",
      }),
      column.accessor("accepted", {
        cell: ({ getValue }) => (
          <Badge variant={getValue() ? "success" : "error"}>
            {getValue() ? (
              <Check aria-hidden="true" data-icon="inline-start" />
            ) : (
              <ShieldAlert aria-hidden="true" data-icon="inline-start" />
            )}
            {getValue() ? "Accepted" : "Rejected"}
          </Badge>
        ),
        header: "Decision",
      }),
      column.accessor("anomaly_score", {
        cell: ({ getValue }) => numericCell(getValue()),
        header: "Anomaly",
      }),
      column.accessor("anomaly_innovation", {
        cell: ({ getValue }) => numericCell(getValue()),
        header: "Innovation",
      }),
      column.accessor("trust", {
        cell: ({ getValue }) => numericCell(getValue()),
        header: "Trust",
      }),
      column.accessor("weight", {
        cell: ({ row }) =>
          row.original.weight_is_defined
            ? numericCell(row.original.weight)
            : numericCell(undefined),
        header: "Normalized weight",
      }),
      column.accessor((client) => client.fingerprint?.l2_norm ?? null, {
        cell: ({ getValue }) => numericCell(getValue()),
        header: "Norm",
        id: "l2_norm",
      }),
      column.accessor(
        (client) => client.fingerprint?.cosine_to_reference ?? null,
        {
          cell: ({ getValue }) => numericCell(getValue()),
          header: "Cosine",
          id: "cosine",
        },
      ),
      column.accessor((client) => client.fingerprint?.sign_agreement ?? null, {
        cell: ({ getValue }) => numericCell(getValue()),
        header: "Sign agreement",
        id: "sign_agreement",
      }),
      column.accessor(
        (client) => client.fingerprint?.validation_loss_delta ?? null,
        {
          cell: ({ getValue }) => numericCell(getValue()),
          header: "Validation Δ",
          id: "validation_loss_delta",
        },
      ),
      column.accessor("reason_codes", {
        cell: ({ getValue }) => {
          const reasons = getValue();
          return (
            <span
              className="block max-w-72 truncate"
              title={reasons.join(", ")}
            >
              {reasons.length > 0 ? reasons.join(", ") : "none"}
            </span>
          );
        },
        header: "Reasons",
      }),
    ],
    [onSelect, round],
  );

  // eslint-disable-next-line react-hooks/incompatible-library -- TanStack Table intentionally returns unstable callbacks; the instance is confined to this component.
  const table = useReactTable({
    columns,
    data: clients,
    enableMultiRowSelection: false,
    getCoreRowModel: getCoreRowModel(),
    getFilteredRowModel: getFilteredRowModel(),
    getRowId: (client) => client.client_id,
    getSortedRowModel: getSortedRowModel(),
    globalFilterFn: (row, _columnId, value) => {
      const query = String(value).trim().toLocaleLowerCase();
      if (!query) return true;
      return (
        row.original.client_id.toLocaleLowerCase().includes(query) ||
        row.original.reason_codes.some((reason) =>
          reason.toLocaleLowerCase().includes(query),
        )
      );
    },
    onColumnVisibilityChange: setColumnVisibility,
    onGlobalFilterChange: setFilter,
    onSortingChange: setSorting,
    state: {
      columnVisibility,
      globalFilter: filter,
      rowSelection: selectedClientId ? { [selectedClientId]: true } : {},
      sorting,
    },
  });

  return (
    <>
      <div className="flex flex-col gap-3 px-5 py-4 sm:flex-row sm:items-center sm:justify-between">
        <Field className="w-full sm:max-w-sm">
          <FieldLabel className="sr-only" htmlFor="client-table-filter">
            Filter by client ID or reason code
          </FieldLabel>
          <InputGroup>
            <InputGroupAddon>
              <Search aria-hidden="true" data-icon="inline-start" />
            </InputGroupAddon>
            <InputGroupInput
              id="client-table-filter"
              onChange={(event) => setFilter(event.target.value)}
              placeholder="Filter client ID or reason"
              type="search"
              value={filter}
            />
          </InputGroup>
        </Field>
        <Popover>
          <PopoverTrigger render={<Button variant="outline" />}>
            <Columns3 aria-hidden="true" data-icon="inline-start" />
            Columns
          </PopoverTrigger>
          <PopoverContent align="end" className="w-64">
            <Fieldset className="flex flex-col gap-3">
              <FieldsetLegend>Visible columns</FieldsetLegend>
              <div className="flex flex-col gap-3">
                {table
                  .getAllLeafColumns()
                  .filter((tableColumn) => tableColumn.getCanHide())
                  .map((tableColumn) => (
                    <Field key={tableColumn.id}>
                      <FieldLabel
                        className="cursor-pointer"
                        htmlFor={`column-${tableColumn.id}`}
                      >
                        <Checkbox
                          checked={tableColumn.getIsVisible()}
                          id={`column-${tableColumn.id}`}
                          onCheckedChange={(checked) =>
                            tableColumn.toggleVisibility(checked)
                          }
                        />
                        {columnNames[tableColumn.id] ?? tableColumn.id}
                      </FieldLabel>
                    </Field>
                  ))}
              </div>
            </Fieldset>
            <PopoverTitle className="sr-only">Visible columns</PopoverTitle>
          </PopoverContent>
        </Popover>
      </div>
      <Separator />

      <Table className="min-w-[1320px]">
        <TableHeader>
          {table.getHeaderGroups().map((headerGroup) => (
            <TableRow key={headerGroup.id}>
              {headerGroup.headers.map((header) => (
                <TableHead key={header.id}>
                  {header.isPlaceholder ? null : (
                    <div className="flex items-center gap-1">
                      {header.column.getCanSort() ? (
                        <Button
                          className="justify-start"
                          onClick={header.column.getToggleSortingHandler()}
                          size="xs"
                          variant="ghost"
                        >
                          {flexRender(
                            header.column.columnDef.header,
                            header.getContext(),
                          )}
                          {header.column.getIsSorted() === "asc" ? (
                            <ArrowUp
                              aria-label="Sorted ascending"
                              data-icon="inline-end"
                            />
                          ) : header.column.getIsSorted() === "desc" ? (
                            <ArrowDown
                              aria-label="Sorted descending"
                              data-icon="inline-end"
                            />
                          ) : null}
                        </Button>
                      ) : (
                        flexRender(
                          header.column.columnDef.header,
                          header.getContext(),
                        )
                      )}
                      <MetricHelp columnId={header.column.id} />
                    </div>
                  )}
                </TableHead>
              ))}
            </TableRow>
          ))}
        </TableHeader>
        <TableBody>
          {table.getRowModel().rows.length === 0 ? (
            <TableRow>
              <TableCell
                className="h-24 text-center"
                colSpan={table.getVisibleLeafColumns().length}
              >
                No clients match this filter.
              </TableCell>
            </TableRow>
          ) : (
            table.getRowModel().rows.map((row) => {
              const selected = row.original.client_id === selectedClientId;
              return (
                <TableRow
                  aria-label={`Inspect ${row.original.client_id}`}
                  aria-selected={selected}
                  className="cursor-pointer"
                  data-state={selected ? "selected" : undefined}
                  key={row.id}
                  onClick={() => onSelect(row.original.client_id)}
                >
                  {row.getVisibleCells().map((cell) => (
                    <TableCell key={cell.id}>
                      {flexRender(
                        cell.column.columnDef.cell,
                        cell.getContext(),
                      )}
                    </TableCell>
                  ))}
                </TableRow>
              );
            })
          )}
        </TableBody>
      </Table>
    </>
  );
}
