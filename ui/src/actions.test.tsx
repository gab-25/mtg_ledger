import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useQuery } from "@tanstack/react-query";
import { useShownUrl } from "@/test/location";
import { useAction } from "./actions";
import { ApiError } from "./api/client";
import { Messages } from "./notifications";
import { renderWithRouter } from "./test/renderPage";

let loads = 0;

function Page({ fn, to }: { fn: () => Promise<unknown>; to?: string }) {
  useQuery({ queryKey: ["counts"], queryFn: () => ++loads });
  const action = useAction(fn, to ? { navigateTo: { href: to } } : undefined);
  return (
    <>
      <Messages />
      <button onClick={() => action.mutate()}>Go</button>
    </>
  );
}

function Pages({ fn, to }: { fn: () => Promise<unknown>; to?: string }) {
  const { pathname } = useShownUrl();
  if (pathname === "/a") return <Page fn={fn} to={to} />;
  if (pathname === "/b") return <><Messages /><p>page b</p></>;
  return null;
}

function renderAction(fn: () => Promise<unknown>, to?: string) {
  renderWithRouter(<Pages fn={fn} to={to} />, "/a");
}

describe("useAction", () => {
  beforeEach(() => {
    loads = 0;
  });

  it("shows the messages and reloads every query (sidebar counters too)", async () => {
    renderAction(() => Promise.resolve({ messages: [{ level: "success", text: "Published 1 listing to CardTrader." }] }));
    await vi.waitFor(() => expect(loads).toBe(1));
    await userEvent.click(screen.getByRole("button", { name: "Go" }));
    expect(await screen.findByText("Published 1 listing to CardTrader.")).toHaveAttribute("data-variant", "success");
    await vi.waitFor(() => expect(loads).toBe(2));
  });

  it("navigates and shows the messages on the next page", async () => {
    renderAction(() => Promise.resolve({ messages: [{ level: "success", text: "Listing removed." }] }), "/b");
    await userEvent.click(screen.getByRole("button", { name: "Go" }));
    expect(await screen.findByText("page b")).toBeInTheDocument();
    expect(screen.getByText("Listing removed.")).toBeInTheDocument();
  });

  it("an error becomes an error message", async () => {
    renderAction(() => Promise.reject(new ApiError("Publish failed: down", 502, "service_error")));
    await userEvent.click(screen.getByRole("button", { name: "Go" }));
    expect(await screen.findByText("Publish failed: down")).toHaveAttribute("data-variant", "error");
  });

  it("validation errors stay with the form", async () => {
    renderAction(() => Promise.reject(new ApiError("bad", 400, "invalid", undefined, { quantity: ["bad"] })));
    await userEvent.click(screen.getByRole("button", { name: "Go" }));
    await vi.waitFor(() => expect(screen.queryByRole("status")).not.toBeInTheDocument());
  });
});
