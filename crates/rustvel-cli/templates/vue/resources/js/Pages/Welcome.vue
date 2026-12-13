<script setup>
import { Link } from "@inertiajs/vue3";
import AppLayout from "../Layouts/AppLayout.vue";

defineProps({ user: Object });
</script>

<template>
  <AppLayout wide bare>
    <nav class="start-nav">
      <Link v-if="user" href="/dashboard">Dashboard</Link>
      <template v-else>
        <Link href="/login">Sign in</Link>
        <Link href="/register">Register</Link>
      </template>
    </nav>
    <div class="start">
      <div class="start-main">
        <div class="start-logo"><img :src="'/favicon.svg'" alt="" />{{ $page.props.appName }}</div>
        <ol>
          <li>Get started by editing <code>resources/js/Pages/Welcome.vue</code>.</li>
          <li>Save and see your changes instantly with <code>rustvel dev</code>.</li>
        </ol>
        <div class="start-buttons">
          <a class="button" href="https://rustvel.com/docs/deployment.html">Deploy now</a>
          <a class="button ghost" href="https://rustvel.com/docs/frontend.html">Read our docs</a>
        </div>
      </div>
      <footer class="start-foot">
        <a href="https://rustvel.com/docs/routing.html">
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M2 3.5h4.5A1.5 1.5 0 0 1 8 5v8a1.5 1.5 0 0 0-1.5-1.5H2zM14 3.5H9.5A1.5 1.5 0 0 0 8 5v8a1.5 1.5 0 0 1 1.5-1.5H14z" /></svg>
          Learn
        </a>
        <a href="https://github.com/hostfog/rustvel/tree/main/examples">
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.5" /><path d="M2 6h12" /></svg>
          Examples
        </a>
        <a href="https://rustvel.com">
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><circle cx="8" cy="8" r="6" /><path d="M2 8h12M8 2c2 2 2 10 0 12M8 2c-2 2-2 10 0 12" /></svg>
          Go to rustvel.com →
        </a>
      </footer>
    </div>
  </AppLayout>
</template>
