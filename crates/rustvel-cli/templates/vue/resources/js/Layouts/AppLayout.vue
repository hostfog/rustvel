<script setup>
import { Head, Link, usePage } from "@inertiajs/vue3";
import { computed } from "vue";

defineProps({ title: String });
const page = usePage();
const auth = computed(() => page.props.auth);
const flash = computed(() => page.props.flash);
</script>

<template>
  <Head :title="title" />
  <header>
    <Link class="brand" href="/">{{ page.props.appName }}</Link>
    <nav>
      <template v-if="auth.user">
        <Link href="/dashboard">Dashboard</Link>
        <Link href="/logout" method="post" as="button" class="link">Sign out</Link>
      </template>
      <template v-else>
        <Link href="/login">Sign in</Link>
        <Link class="button" href="/register">Register</Link>
      </template>
    </nav>
  </header>
  <main>
    <p v-if="flash.status" class="status">{{ flash.status }}</p>
    <slot />
  </main>
</template>
