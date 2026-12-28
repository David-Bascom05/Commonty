---
title: Make a site
description: From a new repository to a page anyone can open.
---

A site is made of the files in a repository. Each push builds it again and puts it live. For now only the owner of this Commonty can have one; others do not see the **Site** tab.

## Before you start

- [Git is set up on your computer](first-push.md).
- One of your own boxes is on: sites are built and held only there.

## A page

1. Create a repository. In a terminal, in a new folder, make a file `index.html`:

```
<!doctype html>
<title>My first site</title>
<h1>My first site</h1>
```

2. Push it:

```
git init -b main
git add .
git commit -m "My first site"
git remote add origin commonty://<you>/<repo>
git push -u origin main
```

3. Open the repository, then **Site**.
4. Check the **Name**. The address is under it.
5. Click **Make the site**. This adds `site.yml` to the repository, which builds the site.

The tab shows the build, then the address. The first time, the address can take a few minutes to work.

## Change it

Run `git pull` once, as `site.yml` was added. Then change the page, commit and push. The new page is live when its build has passed.

## A site with a build

Commonty finds the settings of most tools, such as Vite, Astro or Hugo. For anything else with a `package.json`, it runs `npm run build` and publishes the folder `dist`. Check **Install**, **Build** and **Folder with the built files** before you click **Make the site**.

## Take it down

On the **Site** tab, click **Take down**. The repository stays.

## If something goes wrong

- There is no **Site** tab: sites are not switched on, or the repository is not yours.
- The build failed: open its log on the tab. It says which command stopped.
- The build waits: none of your own boxes is on, or none runs jobs.
- Something private is in the built folder: anyone can read all of it, also when the repository is private. Take the site down, then change the secret.
