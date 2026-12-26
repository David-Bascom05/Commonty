---
title: Fill in passwords in your browser
description: Connect Bitwarden's browser extension to Commonty, on a computer with Linux.
---

Bitwarden's own extension does the filling in. It gets your passwords from Commonty on the same computer, so you need no account with Bitwarden. Commonty must be running and unlocked.

## In Commonty

1. Open **Passwords** from Home, and unlock it.
2. Open the menu at the top right, then **Passwords settings**.
3. Beside **Bitwarden apps**, click **Set up**. This also adds a certificate, made on this computer, to your browsers, so that they accept the address below. Then click **Open**.
4. Under **Trusted by**, look for your browser: Chrome, Chromium, Edge, Brave or Firefox. If it does not say **Trusted**, close the browser and click **Trust**.
5. Copy the address under **Server address for this device**.

## In the browser

1. Install the extension called Bitwarden from your browser's own store, and open it.
2. Where it asks which server, choose self-hosted and paste the address.
3. Choose to log in with SSO. If it asks for an SSO identifier, type `commonty`. If it asks for an email address, use yours at commonty.org.
4. A page opens that says "Approve it in the Commonty app with your PIN."

## Back in Commonty

Commonty comes to the front and names the extension. Type your PIN if it asks for one, and click **Unlock**. The extension signs in, and fills in your logins from then on.

## When it asks again

When Passwords closes, the extension is signed out. That is an hour after you unlocked it, or when Commonty locks. Log in with SSO and your PIN again. [Choose a longer time](settings.md#how-long-it-stays-open) if that is too often.

## If something goes wrong

- The browser warns about the certificate: close the browser, click **Trust** in Commonty, and open it again.
- "Commonty is locked": unlock Commonty, then log in from the extension again.
- The page does not open, or says "The Commonty app is not answering": start Commonty and unlock it, then log in again.
- **Trust** says the store has a password of its own: Firefox has a primary password. In Bitwarden apps, click **Save certificate**, and import the file in Firefox's own settings.
- You missed the question for your PIN: in **Bitwarden apps**, under **Asking to sign in**, click **Allow with PIN**. It waits five minutes.

## Related

- [Other Bitwarden apps, and signing out](bitwarden-apps.md)
- [Passwords settings](settings.md)
