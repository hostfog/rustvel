<script setup>
import { usePage } from "@inertiajs/vue3";
import AppLayout from "../Layouts/AppLayout.vue";

defineProps({ user: Object });
const page = usePage();
</script>

<template>
  <AppLayout>
    <section class="hero">
      <h1>{{ page.props.appName }}</h1>
      <p>Your Rustvel app is running with Vue. Edit <code>resources/js/Pages/Welcome.vue</code> to begin.</p>
      <p v-if="user">Signed in as {{ user.name }}.</p>
    </section>
  </AppLayout>
</template>
