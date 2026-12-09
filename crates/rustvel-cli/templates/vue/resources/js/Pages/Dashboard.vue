<script setup>
import AppLayout from "../Layouts/AppLayout.vue";

defineProps({ user: Object });
</script>

<template>
  <AppLayout title="Dashboard">
    <h1>Dashboard</h1>
    <p>Welcome, {{ user.name }}. You're signed in as {{ user.email }}.</p>
  </AppLayout>
</template>
