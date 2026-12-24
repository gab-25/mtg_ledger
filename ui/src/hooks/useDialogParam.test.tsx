import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Link as RouterLink, useRouter } from "@tanstack/react-router";
import { HrefLink } from "@/router/HrefLink";
import { useShownUrl } from "@/test/location";
import { renderWithRoutes } from "../test/renderPage";
import { DIALOG_STATE, useDialogParam } from "./useDialogParam";

function Probe() {
  const { search } = useShownUrl();
  const router = useRouter();
  const edit = useDialogParam("edit");
  return (
    <>
      <output>{search}</output>
      <span data-testid="pk">{edit.pk ?? "none"}</span>
      <HrefLink href="/?q=b">next list</HrefLink>
      <RouterLink to="." search={edit.open(7)} state={DIALOG_STATE} resetScroll={false}>open</RouterLink>
      <button onClick={edit.close}>close</button>
      <button onClick={() => router.history.back()}>back</button>
    </>
  );
}

const renderAt = async (path: string) => {
  renderWithRoutes({ "/": <Probe /> }, path);
  await screen.findByRole("status");
};
const click = (name: string) => userEvent.click(screen.getByRole(name === "next list" || name === "open" ? "link" : "button", { name }));
const search = () => screen.getByRole("status").textContent;

describe("useDialogParam", () => {
  it("closing a dialog opened in the app goes Back, leaving no entry", async () => {
    await renderAt("/?q=a");
    await click("next list");
    await click("open");
    expect(search()).toBe("?q=b&edit=7");
    await click("close");
    expect(search()).toBe("?q=b");
    await click("back");
    expect(search()).toBe("?q=a");
  });

  it("reads a pk from a route without a schema; another value is no pk", async () => {
    await renderAt("/?rule=new");
    expect(search()).toBe("?rule=new");
    expect(screen.getByTestId("pk")).toHaveTextContent(/^none$/);
  });

  it("closing a dialog loaded directly replaces its URL", async () => {
    await renderAt("/?q=a&edit=7");
    await click("close");
    expect(search()).toBe("?q=a");
  });
});
